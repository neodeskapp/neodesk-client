//! The usage limits' **Bandwidth limit** on macOS (neodeskapp/neodesk#831):
//! pf and dummynet, as resource_control/bandwidth.rs plans it. The pipes
//! (`dnctl`) and the rules in NeoDesk's anchor go when the limit goes, and
//! the reference NeoDesk took on pf's enable (`pfctl -E`) is given back
//! (`pfctl -X`), so pf is as it was. Both live in the kernel and end with a
//! restart, so what NeoDesk loaded is kept in /var/run.

use std::{
    io::Write,
    net::ToSocketAddrs,
    process::{Command, Stdio},
};

use super::super::{bandwidth, Outcome, COMPLIANT, NONCOMPLIANT, UNSUPPORTED};
use hbb_common::log;

const STATE: &str = "/var/run/neodesk-bandwidth";
const PFCTL: &str = "/sbin/pfctl";
const DNCTL: &str = "/usr/sbin/dnctl";

#[derive(Default)]
struct State {
    token: Option<String>,
    pipes: Vec<u32>,
    /// NeoDesk loaded /etc/pf.conf into an empty main ruleset
    main: bool,
}

fn load() -> State {
    let mut state = State::default();
    for line in std::fs::read_to_string(STATE).unwrap_or_default().lines() {
        match line.split_once(' ') {
            Some(("token", token)) => state.token = Some(token.to_owned()),
            Some(("pipe", pipe)) => state.pipes.extend(pipe.parse::<u32>().ok()),
            Some(("main", "loaded")) => state.main = true,
            _ => {}
        }
    }
    state
}

fn save(state: &State) -> std::io::Result<()> {
    if state.token.is_none() && state.pipes.is_empty() && !state.main {
        return match std::fs::remove_file(STATE) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        };
    }
    let mut text = String::new();
    if let Some(token) = &state.token {
        text.push_str(&format!("token {token}\n"));
    }
    for pipe in &state.pipes {
        text.push_str(&format!("pipe {pipe}\n"));
    }
    if state.main {
        text.push_str("main loaded\n");
    }
    std::fs::write(STATE, text)
}

/// Runs a command; its output, or why it failed.
fn run(program: &str, args: &[&str], input: Option<&str>) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("{program}: {err}"))?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin
            .write_all(input.as_bytes())
            .map_err(|err| format!("{program}: {err}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|err| format!("{program}: {err}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if output.status.success() {
        Ok(text)
    } else {
        Err(format!("{} {}: {}", program, args.join(" "), text.trim()))
    }
}

fn server_addresses() -> Vec<std::net::IpAddr> {
    let mut out = Vec::new();
    for option in ["custom-rendezvous-server", "api-server", "relay-server"] {
        let value = hbb_common::config::Config::get_option(option);
        let Some(host) = bandwidth::host(&value) else {
            continue;
        };
        if let Ok(addresses) = (host.as_str(), 0).to_socket_addrs() {
            out.extend(addresses.map(|address| address.ip()));
        }
    }
    out
}

/// Takes NeoDesk's pipes, rules and pf reference away.
fn lift(state: &mut State) -> Result<(), String> {
    run(PFCTL, &["-a", bandwidth::PF_ANCHOR, "-F", "all"], None).ok();
    for pipe in std::mem::take(&mut state.pipes) {
        run(DNCTL, &["pipe", "delete", &pipe.to_string()], None).ok();
    }
    // The main ruleset was empty before NeoDesk loaded pf.conf: empty again
    if state.main {
        match run(PFCTL, &["-f", "-"], Some("")) {
            Ok(_) => state.main = false,
            Err(err) => log::warn!("pf's main rules stay as NeoDesk loaded them: {err}"),
        }
    }
    if let Some(token) = state.token.take().filter(|token| !token.is_empty()) {
        if let Err(err) = run(PFCTL, &["-X", &token], None) {
            log::warn!("pf's enable reference stays: {err}");
        }
    }
    save(state).map_err(|err| format!("{STATE}: {err}"))
}

pub fn apply(bps: Option<u64>) -> Outcome {
    let mut state = load();
    let Some(bps) = bps else {
        return match lift(&mut state) {
            Ok(()) => Outcome::new(COMPLIANT, ""),
            Err(err) => Outcome::new(NONCOMPLIANT, format!("Could not lift the bandwidth limit: {err}")),
        };
    };
    let pf_conf = std::fs::read_to_string("/etc/pf.conf").unwrap_or_default();
    if !pf_conf.contains(bandwidth::PF_DUMMYNET_ANCHOR) {
        lift(&mut state).ok();
        return Outcome::new(
            UNSUPPORTED,
            "This Mac's /etc/pf.conf has no dummynet anchor for com.apple, so NeoDesk can't limit bandwidth",
        );
    }
    match enforce(bps, &mut state) {
        Ok(()) => Outcome::new(COMPLIANT, bandwidth::pf_detail(bps)),
        Err(err) => {
            lift(&mut state).ok();
            Outcome::new(NONCOMPLIANT, format!("Could not limit the bandwidth: {err}"))
        }
    }
}

fn enforce(bps: u64, state: &mut State) -> Result<(), String> {
    let users = run("/usr/bin/dscl", &[".", "-list", "/Users", "UniqueID"], None)?;
    let (pipes, rules) = bandwidth::pf_plan(bps, &bandwidth::macos_users(&users), &server_addresses());
    for (pipe, bps) in &pipes {
        run(
            DNCTL,
            &["pipe", &pipe.to_string(), "config", "bw", &format!("{bps}bit/s")],
            None,
        )?;
    }
    // Pipes of users that are gone
    for old in state.pipes.iter().filter(|old| !pipes.iter().any(|(pipe, _)| pipe == *old)) {
        run(DNCTL, &["pipe", "delete", &old.to_string()], None).ok();
    }
    state.pipes = pipes.iter().map(|(pipe, _)| *pipe).collect();
    save(state).map_err(|err| format!("{STATE}: {err}"))?;
    let mut main = String::new();
    for what in ["rules", "nat", "dummynet"] {
        main.push_str(&run(PFCTL, &["-s", what], None)?);
        main.push('\n');
    }
    match bandwidth::pf_main(&main) {
        bandwidth::PfMain::Anchored => {}
        bandwidth::PfMain::Empty => {
            // What macOS itself loads when something turns pf on
            run(PFCTL, &["-f", "/etc/pf.conf"], None)?;
            state.main = true;
            save(state).map_err(|err| format!("{STATE}: {err}"))?;
        }
        bandwidth::PfMain::Other => {
            return Err(
                "pf's main rules on this Mac were changed and don't evaluate Apple's dummynet anchor"
                    .to_owned(),
            )
        }
    }
    run(PFCTL, &["-a", bandwidth::PF_ANCHOR, "-f", "-"], Some(&rules))?;
    if state.token.is_none() {
        let output = run(PFCTL, &["-E"], None)?;
        // An empty token: pf answered none, nothing to give back later
        state.token = Some(bandwidth::pf_token(&output).unwrap_or_default());
        save(state).map_err(|err| format!("{STATE}: {err}"))?;
    }
    Ok(())
}
