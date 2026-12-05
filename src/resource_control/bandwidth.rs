//! The usage limits' **Bandwidth limit**: what each signed-in user may send
//! and receive, each direction on its own. Linux holds it with nftables:
//! traffic of the sockets in a user's slice (user.slice/user-1000.slice,
//! the same slices the CPU and memory limits use) goes through a rate
//! limiter per user, and packets over the rate are dropped, which slows TCP
//! down to it. Traffic to and from the NeoDesk server is never limited, so
//! the app's own connection stays up, and system services aren't either.
//!
//! macOS holds it with pf and dummynet (neodeskapp/neodesk#831): a pipe
//! each way for each local user, and rules in an anchor of NeoDesk's own
//! under Apple's `dummynet-anchor "com.apple/*"` send the user's sockets'
//! traffic through them ([`pf_plan`]). Loopback and the NeoDesk server are
//! never limited.
//!
//! Standard library only, so `rustc --test` runs this file on its own.

use std::net::IpAddr;

/// The nftables table NeoDesk owns; removing it lifts the limit.
pub const TABLE: &str = "neodesk_bandwidth";

/// Below this a remote session can't run, so such a limit is refused.
pub const MIN_BPS: u64 = 1_000_000;

/// The ruleset for a limit of `bps` bits per second per user and
/// direction, with `exempt` (the NeoDesk server's addresses) left out.
pub fn nft_ruleset(bps: u64, exempt: &[IpAddr]) -> String {
    let bytes = (bps / 8).max(1);
    // A fifth of a second of traffic as burst keeps TCP from stalling
    let burst = (bytes / 5).max(16_000);
    let list = |v4: bool| {
        let mut items: Vec<String> = exempt
            .iter()
            .filter(|ip| ip.is_ipv4() == v4)
            .map(IpAddr::to_string)
            .collect();
        items.sort();
        items.dedup();
        if items.is_empty() {
            String::new()
        } else {
            format!(" elements = {{ {} }};", items.join(", "))
        }
    };
    let limiter = |set: &str| {
        format!("update @{set} {{ socket cgroupv2 level 2 limit rate over {bytes} bytes/second burst {burst} bytes }} drop")
    };
    format!(
        "# NeoDesk resource control: each user's bandwidth, written by NeoDesk from\n\
# the server's usage limits, removed when they go.\n\
table inet {TABLE} {{\n\
\tset exempt4 {{ type ipv4_addr; flags interval;{} }}\n\
\tset exempt6 {{ type ipv6_addr; flags interval;{} }}\n\
\tset up {{ type cgroupsv2; size 65535; flags dynamic,timeout; timeout 1m; }}\n\
\tset down {{ type cgroupsv2; size 65535; flags dynamic,timeout; timeout 1m; }}\n\
\tchain output {{\n\
\t\ttype filter hook output priority filter; policy accept;\n\
\t\toif \"lo\" accept\n\
\t\tsocket cgroupv2 level 1 != \"user.slice\" accept\n\
\t\tip daddr @exempt4 accept\n\
\t\tip6 daddr @exempt6 accept\n\
\t\t{}\n\
\t}}\n\
\tchain input {{\n\
\t\ttype filter hook input priority filter; policy accept;\n\
\t\tiif \"lo\" accept\n\
\t\tsocket cgroupv2 level 1 != \"user.slice\" accept\n\
\t\tip saddr @exempt4 accept\n\
\t\tip6 saddr @exempt6 accept\n\
\t\t{}\n\
\t}}\n\
}}\n",
        list(true),
        list(false),
        limiter("up"),
        limiter("down"),
    )
}

/// The host of a server option (`host`, `host:port`, `[v6]:port`,
/// `https://host/path`), None for an empty one.
pub fn host(option: &str) -> Option<String> {
    let rest = option.trim();
    let rest = rest.split_once("://").map_or(rest, |(_, rest)| rest);
    let rest = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let rest = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
    let host = if let Some(v6) = rest.strip_prefix('[') {
        v6.split(']').next().unwrap_or(v6)
    } else if rest.matches(':').count() == 1 {
        rest.split(':').next().unwrap_or(rest)
    } else {
        rest
    };
    (!host.is_empty()).then(|| host.to_owned())
}

/// The report's reason for a limit that is followed.
pub fn detail(bps: u64) -> String {
    format!(
        "{} Mbit/s each way for each user (nftables), the NeoDesk server exempt",
        mbit(bps)
    )
}

pub fn mbit(bps: u64) -> String {
    if bps % 1_000_000 == 0 {
        (bps / 1_000_000).to_string()
    } else {
        format!("{:.1}", bps as f64 / 1_000_000.0)
    }
}

/// The pf anchor NeoDesk owns on macOS; flushing it lifts the limit.
pub const PF_ANCHOR: &str = "com.apple/neodesk";
/// The anchor macOS's own pf.conf evaluates NeoDesk's under.
pub const PF_DUMMYNET_ANCHOR: &str = "dummynet-anchor \"com.apple/*\"";
/// The first dummynet pipe NeoDesk uses; each user has two, up and down.
pub const PF_FIRST_PIPE: u32 = 41_000;

/// macOS: the dummynet pipes (number and bits per second) and the pf rules
/// for a limit of `bps` per user and direction, for the local users `uids`
/// (people, from 501), with `exempt` (the NeoDesk server) left out.
pub fn pf_plan(bps: u64, uids: &[u32], exempt: &[IpAddr]) -> (Vec<(u32, u64)>, String) {
    let mut uids: Vec<u32> = uids.iter().copied().filter(|uid| (501..60_000).contains(uid)).collect();
    uids.sort();
    uids.dedup();
    let mut exempt: Vec<String> = exempt.iter().map(IpAddr::to_string).collect();
    exempt.sort();
    exempt.dedup();
    let mut rules = String::from(
        "# NeoDesk resource control: each user's bandwidth, written by NeoDesk from\n\
# the server's usage limits, removed when they go.\n",
    );
    rules.push_str(&if exempt.is_empty() {
        "table <neodesk_exempt> persist\n".to_owned()
    } else {
        format!("table <neodesk_exempt> persist {{ {} }}\n", exempt.join(", "))
    });
    let mut pipes = Vec::new();
    for (i, uid) in uids.iter().enumerate() {
        let up = PF_FIRST_PIPE + 2 * i as u32;
        let down = up + 1;
        pipes.push((up, bps));
        pipes.push((down, bps));
        rules.push_str(&format!(
            "dummynet out on ! lo0 proto {{ tcp, udp }} from any to ! <neodesk_exempt> user {uid} pipe {up}\n\
dummynet in on ! lo0 proto {{ tcp, udp }} from ! <neodesk_exempt> to any user {uid} pipe {down}\n"
        ));
    }
    (pipes, rules)
}

/// The local users of `dscl . -list /Users UniqueID`: people from 501.
pub fn macos_users(listing: &str) -> Vec<u32> {
    listing
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let name = parts.next()?;
            let uid = parts.next()?.parse::<u32>().ok()?;
            (!name.starts_with('_') && (501..60_000).contains(&uid)).then_some(uid)
        })
        .collect()
}

/// The token `pfctl -E` prints ("Token : 12345"), which `pfctl -X` takes to
/// give the enable back.
pub fn pf_token(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.trim() == "Token" && value.trim().chars().all(|c| c.is_ascii_digit()) && !value.trim().is_empty())
            .then(|| value.trim().to_owned())
    })
}

/// What pf's main ruleset holds, from `pfctl -s rules`, `-s nat` and
/// `-s dummynet` put together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PfMain {
    /// Nothing loaded: pf.conf was never loaded, so Apple's
    /// `dummynet-anchor "com.apple/*"`, and NeoDesk's anchor under it, are
    /// never evaluated. NeoDesk loads /etc/pf.conf and empties the main
    /// ruleset again when the limit goes.
    Empty,
    /// Apple's dummynet anchor is there: NeoDesk's anchor is evaluated.
    Anchored,
    /// Someone loaded rules without it: NeoDesk leaves them alone.
    Other,
}

pub fn pf_main(listing: &str) -> PfMain {
    let rules: Vec<&str> = listing
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.starts_with("No ALTQ support")
                && !line.starts_with("ALTQ related functions")
        })
        .collect();
    if rules.iter().any(|line| line.starts_with(PF_DUMMYNET_ANCHOR)) {
        PfMain::Anchored
    } else if rules.is_empty() {
        PfMain::Empty
    } else {
        PfMain::Other
    }
}

/// The report's reason for a limit macOS follows.
pub fn pf_detail(bps: u64) -> String {
    format!(
        "{} Mbit/s each way for each user (pf and dummynet), the NeoDesk server exempt",
        mbit(bps)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ruleset_limits_each_users_slice_and_leaves_the_server_out() {
        let exempt: Vec<IpAddr> = ["203.0.113.5", "2001:db8::1", "203.0.113.5", "198.51.100.7"]
            .iter()
            .map(|ip| ip.parse().unwrap())
            .collect();
        let text = nft_ruleset(10_000_000, &exempt);
        assert!(text.contains("set exempt4 { type ipv4_addr; flags interval; elements = { 198.51.100.7, 203.0.113.5 }; }"), "{text}");
        assert!(
            text.contains(
                "set exempt6 { type ipv6_addr; flags interval; elements = { 2001:db8::1 }; }"
            ),
            "{text}"
        );
        // 10 Mbit/s is 1.25 MB/s, per slice (level 2: user-1000.slice)
        assert!(text.contains("update @up { socket cgroupv2 level 2 limit rate over 1250000 bytes/second burst 250000 bytes } drop"), "{text}");
        assert!(
            text.contains("update @down { socket cgroupv2 level 2"),
            "{text}"
        );
        assert!(text.contains("socket cgroupv2 level 1 != \"user.slice\" accept"));
        // The exemptions come before the limiter in both chains
        for chain in ["chain output", "chain input"] {
            let body = &text[text.find(chain).unwrap()..];
            let body = &body[..body.find("\t}").unwrap()];
            let exempt_at = body.find("@exempt4").unwrap();
            let limit_at = body.find("update @").unwrap();
            assert!(exempt_at < limit_at, "{body}");
            assert!(body.find("\"lo\"").unwrap() < limit_at);
        }
        let none = nft_ruleset(1_000_000, &[]);
        assert!(
            none.contains("set exempt4 { type ipv4_addr; flags interval; }"),
            "{none}"
        );
        assert!(
            none.contains("limit rate over 125000 bytes/second burst 25000 bytes"),
            "{none}"
        );
    }

    #[test]
    fn server_hosts_are_read_from_the_options() {
        for (option, want) in [
            ("desk.example.com", Some("desk.example.com")),
            ("desk.example.com:21116", Some("desk.example.com")),
            (
                "https://desk.example.com:3375/api",
                Some("desk.example.com"),
            ),
            ("http://user@10.0.0.5", Some("10.0.0.5")),
            ("[2001:db8::1]:21116", Some("2001:db8::1")),
            ("2001:db8::1", Some("2001:db8::1")),
            ("  ", None),
        ] {
            assert_eq!(host(option).as_deref(), want, "{option}");
        }
    }

    #[test]
    fn the_reason_names_the_limit() {
        assert!(detail(25_000_000).starts_with("25 Mbit/s each way for each user"));
        assert_eq!(mbit(1_500_000), "1.5");
    }

    /// neodesk#831: macOS limits each user's sockets with a pipe each way
    #[test]
    fn macos_sends_each_users_traffic_through_pipes_of_its_own() {
        let exempt: Vec<IpAddr> = vec!["203.0.113.7".parse().unwrap(), "2001:db8::7".parse().unwrap()];
        let (pipes, rules) = pf_plan(8_000_000, &[502, 501, 0, 248, 501], &exempt);
        assert_eq!(pipes, vec![(41_000, 8_000_000), (41_001, 8_000_000), (41_002, 8_000_000), (41_003, 8_000_000)]);
        assert!(rules.contains("table <neodesk_exempt> persist { 2001:db8::7, 203.0.113.7 }"), "{rules}");
        assert!(rules.contains("dummynet out on ! lo0 proto { tcp, udp } from any to ! <neodesk_exempt> user 501 pipe 41000"));
        assert!(rules.contains("dummynet in on ! lo0 proto { tcp, udp } from ! <neodesk_exempt> to any user 501 pipe 41001"));
        assert!(rules.contains("user 502 pipe 41002") && rules.contains("user 502 pipe 41003"));
        // root and system accounts are never limited
        assert!(!rules.contains("user 0 ") && !rules.contains("user 248 "));
        let (pipes, rules) = pf_plan(8_000_000, &[], &[]);
        assert!(pipes.is_empty());
        assert!(rules.contains("table <neodesk_exempt> persist\n"));
    }

    /// neodesk#837: on a Mac where nothing loaded pf.conf the main ruleset
    /// is empty, Apple's dummynet anchor isn't evaluated and NeoDesk's
    /// pipes saw no packet
    #[test]
    fn pfs_main_ruleset_says_whether_neodesks_anchor_is_evaluated() {
        let altq = "No ALTQ support in kernel\nALTQ related functions disabled\n";
        assert_eq!(pf_main(""), PfMain::Empty);
        assert_eq!(pf_main(altq), PfMain::Empty);
        let apple = format!(
            "{altq}scrub-anchor \"com.apple/*\" all fragment reassemble\nanchor \"com.apple/*\" all\n{altq}nat-anchor \"com.apple/*\" all\nrdr-anchor \"com.apple/*\" all\n{altq}dummynet-anchor \"com.apple/*\" all\n"
        );
        assert_eq!(pf_main(&apple), PfMain::Anchored);
        assert_eq!(pf_main(&format!("{altq}pass in all\nblock out proto udp all\n")), PfMain::Other);
    }

    #[test]
    fn macos_users_and_the_pf_token_are_read() {
        let listing = "_mbsetupuser 248\nroot 0\nnobody -2\nrunner 501\nanna 502\n_spotlight 89\n";
        assert_eq!(macos_users(listing), vec![501, 502]);
        assert_eq!(pf_token("No ALTQ support in kernel\npf enabled\nToken : 1234567890\n"), Some("1234567890".to_owned()));
        assert_eq!(pf_token("pf already enabled\n"), None);
    }
}
