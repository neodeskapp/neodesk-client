//! Each user's bandwidth on Linux with an nftables table of NeoDesk's own
//! (see resource_control::bandwidth). The table is loaded again when it is
//! missing, as after a firewall reload that flushed every table.

use std::{net::ToSocketAddrs, path::Path, sync::Mutex, time::Duration};

use super::sys;
use crate::resource_control::{
    bandwidth::{self, TABLE},
    Outcome, COMPLIANT, NONCOMPLIANT, UNSUPPORTED,
};

/// The ruleset loaded last: loading it again would reset the limiters
static LOADED: Mutex<Option<String>> = Mutex::new(None);

fn nft() -> Option<&'static str> {
    sys::find(&["/usr/sbin/nft", "/sbin/nft", "/usr/bin/nft"])
}

fn table_exists(nft: &str) -> bool {
    sys::run(
        nft,
        &["list", "table", "inet", TABLE],
        None,
        Duration::from_secs(20),
    )
    .is_ok()
}

/// The addresses of the NeoDesk server this computer uses.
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

pub fn apply(bps: Option<u64>) -> Outcome {
    let nft = nft();
    let mut loaded = LOADED.lock().unwrap_or_else(|err| err.into_inner());
    let Some(bps) = bps else {
        *loaded = None;
        if let Some(nft) = nft {
            if table_exists(nft) {
                if let Err(err) = sys::run(
                    nft,
                    &["delete", "table", "inet", TABLE],
                    None,
                    Duration::from_secs(20),
                ) {
                    return Outcome::new(
                        NONCOMPLIANT,
                        format!("Could not lift the bandwidth limit: {err}"),
                    );
                }
            }
        }
        return Outcome::new(COMPLIANT, "");
    };
    let Some(nft) = nft else {
        return Outcome::new(UNSUPPORTED, "Bandwidth limits need nftables (nft) on Linux");
    };
    if !Path::new("/sys/fs/cgroup/user.slice").is_dir() {
        return Outcome::new(
            UNSUPPORTED,
            "Bandwidth limits need systemd with cgroup v2 on Linux",
        );
    }
    let ruleset = bandwidth::nft_ruleset(bps, &server_addresses());
    if loaded.as_deref() == Some(ruleset.as_str()) && table_exists(nft) {
        return Outcome::new(COMPLIANT, bandwidth::detail(bps));
    }
    *loaded = None;
    // Replaces the table in one transaction
    let script = format!("add table inet {TABLE}\ndelete table inet {TABLE}\n{ruleset}");
    match sys::run(nft, &["-f", "-"], Some(&script), Duration::from_secs(30)) {
        Ok(_) if table_exists(nft) => {
            *loaded = Some(ruleset);
            Outcome::new(COMPLIANT, bandwidth::detail(bps))
        }
        Ok(_) => Outcome::new(NONCOMPLIANT, "The bandwidth limit did not stay loaded"),
        Err(err) => Outcome::new(
            NONCOMPLIANT,
            format!("This system's nftables can't limit each user: {err}"),
        ),
    }
}
