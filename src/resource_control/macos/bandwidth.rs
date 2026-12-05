//! The usage limits' **Bandwidth limit** on macOS: not followed, as macOS
//! can't hold it per user (resource_control/bandwidth.rs,
//! [`MACOS_UNSUPPORTED`](super::super::bandwidth::MACOS_UNSUPPORTED)). What
//! an earlier build loaded for it goes: the pipes (`dnctl`), the rules in
//! NeoDesk's pf anchor, the reference it took on pf's enable (`pfctl -X`
//! gives it back) and the main ruleset it loaded. That state is in
//! /var/run, like pf's, which a restart empties too.

use std::process::{Command, Stdio};

use super::super::{bandwidth, Outcome, COMPLIANT, NONCOMPLIANT, UNSUPPORTED};
use hbb_common::log;

const STATE: &str = "/var/run/neodesk-bandwidth";
const PFCTL: &str = "/sbin/pfctl";
const DNCTL: &str = "/usr/sbin/dnctl";

/// What an earlier build left: pf's enable token, its pipes, whether it
/// loaded the main ruleset.
#[derive(Default)]
struct Leftovers {
    token: Option<String>,
    pipes: Vec<u32>,
    main: bool,
}

fn load() -> Option<Leftovers> {
    let text = std::fs::read_to_string(STATE).ok()?;
    let mut left = Leftovers::default();
    for line in text.lines() {
        match line.split_once(' ') {
            Some(("token", token)) => left.token = Some(token.to_owned()),
            Some(("pipe", pipe)) => left.pipes.extend(pipe.parse::<u32>().ok()),
            Some(("main", "loaded")) => left.main = true,
            _ => {}
        }
    }
    Some(left)
}

fn run(program: &str, args: &[&str], input: Option<&str>) -> Result<(), String> {
    use std::io::Write;
    let mut child = Command::new(program)
        .args(args)
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::null())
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
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{} {}: {}",
            program,
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Takes what an earlier build loaded away.
fn lift(left: Leftovers) -> Result<(), String> {
    run(PFCTL, &["-a", bandwidth::PF_ANCHOR, "-F", "all"], None).ok();
    for pipe in left.pipes {
        run(DNCTL, &["pipe", "delete", &pipe.to_string()], None).ok();
    }
    if left.main {
        if let Err(err) = run(PFCTL, &["-f", "-"], Some("")) {
            log::warn!("pf's main rules stay as NeoDesk loaded them: {err}");
        }
    }
    if let Some(token) = left.token.filter(|token| !token.is_empty()) {
        if let Err(err) = run(PFCTL, &["-X", &token], None) {
            log::warn!("pf's enable reference stays: {err}");
        }
    }
    match std::fs::remove_file(STATE) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(format!("{STATE}: {err}")),
        _ => Ok(()),
    }
}

pub fn apply(bps: Option<u64>) -> Outcome {
    if let Some(left) = load() {
        if let Err(err) = lift(left) {
            return Outcome::new(NONCOMPLIANT, format!("Could not lift the bandwidth limit: {err}"));
        }
    }
    match bps {
        Some(_) => Outcome::new(UNSUPPORTED, bandwidth::MACOS_UNSUPPORTED),
        None => Outcome::new(COMPLIANT, ""),
    }
}
