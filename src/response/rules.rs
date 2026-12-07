//! The isolation's firewall rules as text, per platform, for a resolved
//! allow list ([`Plan`]). Nothing here runs a program: firewall.rs hands
//! the text to the platform's tool. Every object the rules create carries
//! NeoDesk's own name, so the removal takes exactly those and nothing else:
//!
//! - Linux, nftables: the table `inet neodesk_isolation`. Its base chains
//!   come before other tables' at the same hooks and a drop there is final,
//!   so no rule another product adds lets traffic past it.
//! - macOS: the pf anchor `com.apple/neodesk.isolation`.
//! - Windows: Windows Firewall rules whose names start with
//!   `NeoDesk-isolation-`.
//!
//! What stays open while isolated (wire format 5.2): loopback; DHCP (UDP
//! 67 and 68, on IPv6 546 and 547) and the ICMPv6 messages of neighbour
//! discovery and router advertisements; DNS (UDP and TCP 53) to the
//! system's resolvers only; each allowed address on its allowed ports, with
//! the answers to the device's own connections there.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// One address the device may connect to, on one port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Target {
    pub addr: IpAddr,
    pub port: u16,
    pub tcp: bool,
}

/// What the firewall lets through, resolved: the allow list's and the
/// device's own servers' addresses with their ports, and the system's DNS
/// resolvers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub targets: BTreeSet<Target>,
    pub resolvers: BTreeSet<IpAddr>,
}

impl Plan {
    /// The targets with the resolvers' DNS ports, as the rules allow them.
    pub fn all_targets(&self) -> BTreeSet<Target> {
        let mut all = self.targets.clone();
        for addr in &self.resolvers {
            all.insert(Target { addr: *addr, port: 53, tcp: false });
            all.insert(Target { addr: *addr, port: 53, tcp: true });
        }
        all
    }
}

pub const NFT_TABLE: &str = "neodesk_isolation";
pub const PF_ANCHOR: &str = "com.apple/neodesk.isolation";
pub const WIN_PREFIX: &str = "NeoDesk-isolation-";

const ICMPV6_ND: [&str; 5] = [
    "nd-router-solicit",
    "nd-router-advert",
    "nd-neighbor-solicit",
    "nd-neighbor-advert",
    "nd-redirect",
];

fn proto(tcp: bool) -> &'static str {
    if tcp {
        "tcp"
    } else {
        "udp"
    }
}

/// The nftables script: replaces NeoDesk's table in one transaction (the
/// table is created empty first so the delete never fails).
pub fn nftables(plan: &Plan) -> String {
    let mut out = String::new();
    out.push_str(&format!("table inet {NFT_TABLE}\n"));
    out.push_str(&format!("delete table inet {NFT_TABLE}\n"));
    out.push_str(&format!("table inet {NFT_TABLE} {{\n"));
    out.push_str("\tchain input {\n");
    out.push_str("\t\ttype filter hook input priority filter - 10; policy drop;\n");
    out.push_str("\t\tiif \"lo\" accept\n");
    out.push_str("\t\tct state established,related accept\n");
    out.push_str("\t\tudp sport 67 udp dport 68 accept\n");
    out.push_str("\t\tudp sport 547 udp dport 546 accept\n");
    out.push_str(&format!("\t\ticmpv6 type {{ {} }} accept\n", ICMPV6_ND.join(", ")));
    out.push_str("\t}\n");
    out.push_str("\tchain output {\n");
    out.push_str("\t\ttype filter hook output priority filter - 10; policy drop;\n");
    out.push_str("\t\toif \"lo\" accept\n");
    out.push_str("\t\tudp sport 68 udp dport 67 accept\n");
    out.push_str("\t\tudp sport 546 udp dport 547 accept\n");
    out.push_str(&format!("\t\ticmpv6 type {{ {} }} accept\n", ICMPV6_ND.join(", ")));
    for t in plan.all_targets() {
        let family = if t.addr.is_ipv4() { "ip" } else { "ip6" };
        out.push_str(&format!(
            "\t\t{family} daddr {} {} dport {} accept\n",
            t.addr,
            proto(t.tcp),
            t.port
        ));
    }
    out.push_str("\t}\n");
    out.push_str("\tchain forward {\n");
    out.push_str("\t\ttype filter hook forward priority filter - 10; policy drop;\n");
    out.push_str("\t}\n");
    out.push_str("}\n");
    out
}

/// The nftables script that removes NeoDesk's table, whether it is there
/// or not.
pub fn nftables_removal() -> String {
    format!("table inet {NFT_TABLE}\ndelete table inet {NFT_TABLE}\n")
}

/// The pf rules of NeoDesk's anchor. Every rule is `quick`, so nothing in
/// the main ruleset after the anchor lets traffic through again.
pub fn pf(plan: &Plan) -> String {
    let mut out = String::new();
    out.push_str("pass quick on lo0 all\n");
    out.push_str("pass out quick inet proto udp from any port 68 to any port 67\n");
    out.push_str("pass in quick inet proto udp from any port 67 to any port 68\n");
    out.push_str("pass out quick inet6 proto udp from any port 546 to any port 547\n");
    out.push_str("pass in quick inet6 proto udp from any port 547 to any port 546\n");
    out.push_str(
        "pass quick inet6 proto icmp6 icmp6-type { routersol, routeradv, neighbrsol, neighbradv, redir }\n",
    );
    for t in plan.all_targets() {
        let family = if t.addr.is_ipv4() { "inet" } else { "inet6" };
        out.push_str(&format!(
            "pass out quick {family} proto {} to {} port {} keep state\n",
            proto(t.tcp),
            t.addr,
            t.port
        ));
    }
    out.push_str("block drop quick all\n");
    out
}

/// One Windows Firewall rule NeoDesk adds; all of them block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WinRule {
    pub name: String,
    pub dir: &'static str,
    /// "any", "tcp", "udp", "icmpv4", "icmpv6" or a protocol number
    pub protocol: String,
    /// ICMP message types the rule takes; empty for all.
    pub icmp_types: Vec<u8>,
    /// Remote addresses and ranges; empty for any.
    pub remote_ip: Vec<String>,
    /// Remote ports and ranges; empty for any.
    pub remote_port: Vec<String>,
    /// Local ports and ranges; empty for any.
    pub local_port: Vec<String>,
}

/// The rule group every rule of NeoDesk's carries in Windows Firewall.
pub const WIN_GROUP: &str = "NeoDesk isolation";

impl WinRule {
    /// The IP protocol number the firewall's COM interface takes (256 for
    /// any).
    fn protocol_number(&self) -> u16 {
        match self.protocol.as_str() {
            "any" => 256,
            "tcp" => 6,
            "udp" => 17,
            "icmpv4" => 1,
            "icmpv6" => 58,
            n => n.parse().unwrap_or(256),
        }
    }

    /// PowerShell that adds the rule through the firewall's COM interface
    /// (`$fw`, HNetCfg.FwPolicy2). Every value is NeoDesk's own name, a
    /// number or an address the device formatted.
    pub fn powershell(&self) -> String {
        let mut out = format!(
            "$r = New-Object -ComObject HNetCfg.FWRule; $r.Name = '{}'; $r.Grouping = '{WIN_GROUP}'; $r.Direction = {}; $r.Action = 0; $r.Protocol = {}; ",
            self.name,
            if self.dir == "in" { 1 } else { 2 },
            self.protocol_number()
        );
        if !self.icmp_types.is_empty() {
            let types: Vec<String> = self.icmp_types.iter().map(|t| format!("{t}:*")).collect();
            out.push_str(&format!("$r.IcmpTypesAndCodes = '{}'; ", types.join(",")));
        }
        if !self.remote_ip.is_empty() {
            out.push_str(&format!("$r.RemoteAddresses = '{}'; ", self.remote_ip.join(",")));
        }
        if !self.remote_port.is_empty() {
            out.push_str(&format!("$r.RemotePorts = '{}'; ", self.remote_port.join(",")));
        }
        if !self.local_port.is_empty() {
            out.push_str(&format!("$r.LocalPorts = '{}'; ", self.local_port.join(",")));
        }
        out.push_str("$r.Profiles = 2147483647; $r.Enabled = $true; $fw.Rules.Add($r)");
        out
    }

    /// The rule as one line of text, for the tests and the log.
    pub fn text(&self) -> String {
        let mut out = format!("name={} dir={} action=block protocol={}", self.name, self.dir, self.protocol);
        if !self.icmp_types.is_empty() {
            let types: Vec<String> = self.icmp_types.iter().map(|t| t.to_string()).collect();
            out.push_str(&format!(" icmptypes={}", types.join(",")));
        }
        for (key, list) in [("remoteip", &self.remote_ip), ("remoteport", &self.remote_port), ("localport", &self.local_port)] {
            if !list.is_empty() {
                out.push_str(&format!(" {key}={}", list.join(",")));
            }
        }
        out
    }
}

/// Addresses as numbers on one line: IPv4 and IPv6 apart.
fn ranges_text(ranges: &[(u128, u128)], v6: bool) -> Vec<String> {
    let addr = |n: u128| -> String {
        if v6 {
            Ipv6Addr::from(n).to_string()
        } else {
            Ipv4Addr::from(n as u32).to_string()
        }
    };
    ranges
        .iter()
        .map(|(a, b)| if a == b { addr(*a) } else { format!("{}-{}", addr(*a), addr(*b)) })
        .collect()
}

/// The ranges of `0..=max` that `taken` (sorted, inclusive ranges) leaves.
fn complement(taken: &[(u128, u128)], max: u128) -> Vec<(u128, u128)> {
    let mut sorted = taken.to_vec();
    sorted.sort();
    let mut out = Vec::new();
    let mut next: u128 = 0;
    let mut done = false;
    for (a, b) in sorted {
        if done {
            break;
        }
        if a > next {
            out.push((next, a - 1));
        }
        if b >= next {
            if b == max {
                done = true;
            } else {
                next = b + 1;
            }
        }
    }
    if !done {
        out.push((next, max));
    }
    out
}

fn ports_complement(ports: &BTreeSet<u16>) -> Vec<String> {
    let taken: Vec<(u128, u128)> = ports.iter().map(|p| (*p as u128, *p as u128)).collect();
    complement(&taken, 65535)
        .into_iter()
        .filter_map(|(a, b)| {
            // Port 0 isn't a port Windows Firewall takes
            let a = a.max(1);
            (a <= b).then(|| if a == b { a.to_string() } else { format!("{a}-{b}") })
        })
        .collect()
}

fn v4(n: [u8; 4]) -> u128 {
    u32::from_be_bytes(n) as u128
}

fn prefix6(addr: Ipv6Addr, bits: u32) -> (u128, u128) {
    let n = u128::from(addr);
    let mask = if bits == 0 { 0 } else { u128::MAX << (128 - bits) };
    (n & mask, (n & mask) | !mask)
}

/// Rules per family split so no rule carries more than this many address
/// entries.
const WIN_CHUNK: usize = 200;

/// IP protocols other than TCP, UDP and ICMP that carry traffic, by
/// number: IP-in-IP, IPv6-in-IPv4, GRE, ESP, AH, IPIP, EtherIP, ENCAP,
/// PIM, IPComp, VRRP, L2TP, SCTP, UDP-Lite, MPLS-in-IP.
const WIN_OTHER_PROTOCOLS: [u8; 15] = [4, 41, 47, 50, 51, 94, 97, 98, 103, 108, 112, 115, 132, 136, 137];
/// ICMPv4 message types blocked both ways; the error messages (3
/// destination unreachable with "fragmentation needed", 11 time exceeded,
/// 12 parameter problem) pass.
const WIN_ICMPV4_BLOCKED: [u8; 11] = [0, 5, 8, 9, 10, 13, 14, 15, 16, 17, 18];
/// ICMPv6 message types blocked both ways: echo request and reply, node
/// information. The errors (1 to 4, "packet too big" among them) pass.
const WIN_ICMPV6_BLOCKED: [u8; 4] = [128, 129, 139, 140];
/// ICMPv6 neighbour discovery and router messages: from the local link
/// only.
const WIN_ICMPV6_LOCAL_ONLY: [u8; 5] = [133, 134, 135, 136, 137];

/// The ranges `from` without the single addresses in `points`.
fn subtract(from: &[(u128, u128)], points: &[(u128, u128)]) -> Vec<(u128, u128)> {
    let mut out = Vec::new();
    for &(a, b) in from {
        let mut inside: Vec<u128> = points.iter().map(|p| p.0).filter(|p| *p >= a && *p <= b).collect();
        inside.sort();
        inside.dedup();
        let mut start = Some(a);
        for p in inside {
            if let Some(s) = start {
                if p > s {
                    out.push((s, p - 1));
                }
            }
            start = p.checked_add(1).filter(|s| *s <= b);
        }
        if let Some(s) = start {
            out.push((s, b));
        }
    }
    out
}

/// The Windows Firewall rules. Windows Firewall lets traffic through
/// unless a block rule matches, and a block rule wins over every allow
/// rule, so NeoDesk adds only block rules: for everything except the
/// allowed addresses, and for the allowed addresses on every other port.
/// Answers to the device's own connections pass, as Windows Firewall keeps
/// the state of a connection it let out. `generation` makes the names of
/// one set unique, so a new set goes in before the old one goes out.
pub fn windows(plan: &Plan, generation: u64) -> Vec<WinRule> {
    let all = plan.all_targets();
    // Per address: its TCP and UDP ports
    let mut ports: BTreeMap<IpAddr, (BTreeSet<u16>, BTreeSet<u16>)> = BTreeMap::new();
    for t in &all {
        // Loopback stays open whole: no rule names it
        if t.addr.is_loopback() {
            continue;
        }
        let entry = ports.entry(t.addr).or_default();
        if t.tcp {
            entry.0.insert(t.port);
        } else {
            entry.1.insert(t.port);
        }
    }
    let loopback4 = (v4([127, 0, 0, 0]), v4([127, 255, 255, 255]));
    let broadcast = (v4([255, 255, 255, 255]), v4([255, 255, 255, 255]));
    let link_local = prefix6("fe80::".parse().unwrap(), 10);
    let multicast6 = prefix6("ff00::".parse().unwrap(), 8);
    let loopback6 = prefix6(Ipv6Addr::LOCALHOST, 128);
    let mut taken4 = vec![loopback4, broadcast];
    let mut taken6 = vec![loopback6, link_local, multicast6];
    for addr in ports.keys() {
        match addr {
            IpAddr::V4(a) => taken4.push((u32::from(*a) as u128, u32::from(*a) as u128)),
            IpAddr::V6(a) => taken6.push((u128::from(*a), u128::from(*a))),
        }
    }
    let mut rules = Vec::new();
    let mut n = 0;
    let mut push_icmp = |dir: &'static str,
                         protocol: &str,
                         icmp_types: &[u8],
                         remote_ip: Vec<String>,
                         remote_port: Vec<String>,
                         local_port: Vec<String>| {
        n += 1;
        rules.push(WinRule {
            name: format!("{WIN_PREFIX}{generation}-{n}"),
            dir,
            protocol: protocol.to_owned(),
            icmp_types: icmp_types.to_vec(),
            remote_ip,
            remote_port,
            local_port,
        });
    };
    macro_rules! push {
        ($dir:expr, $protocol:expr, $ip:expr, $rport:expr, $lport:expr $(,)?) => {
            push_icmp($dir, $protocol, &[], $ip, $rport, $lport)
        };
    }
    // Out: everything to every address that is not allowed
    let mut others = ranges_text(&complement(&taken4, u32::MAX as u128), false);
    others.extend(ranges_text(&complement(&taken6, u128::MAX), true));
    for chunk in others.chunks(WIN_CHUNK) {
        push!("out", "any", chunk.to_vec(), vec![], vec![]);
    }
    // Out: the allowed addresses on their other ports, grouped by the
    // ports they keep
    let mut by_ports: BTreeMap<(bool, Vec<String>), Vec<String>> = BTreeMap::new();
    for (addr, (tcp, udp)) in &ports {
        by_ports
            .entry((true, ports_complement(tcp)))
            .or_default()
            .push(addr.to_string());
        by_ports
            .entry((false, ports_complement(udp)))
            .or_default()
            .push(addr.to_string());
    }
    for ((tcp, blocked), addrs) in by_ports {
        if blocked.is_empty() {
            continue;
        }
        for chunk in addrs.chunks(WIN_CHUNK) {
            push!("out", proto(tcp), chunk.to_vec(), blocked.clone(), vec![]);
        }
    }
    // Out: to the allowed addresses no other protocol than the list names,
    // and of ICMP only the error messages path MTU discovery needs. A rule
    // can't say "every protocol but TCP and UDP", so the protocols that
    // carry traffic are named one by one.
    let allowed: Vec<String> = ports.keys().map(|a| a.to_string()).collect();
    let allowed4: Vec<String> = ports.keys().filter(|a| a.is_ipv4()).map(|a| a.to_string()).collect();
    let allowed6: Vec<String> = ports.keys().filter(|a| a.is_ipv6()).map(|a| a.to_string()).collect();
    for chunk in allowed.chunks(WIN_CHUNK) {
        for p in WIN_OTHER_PROTOCOLS {
            push!("out", &p.to_string(), chunk.to_vec(), vec![], vec![]);
        }
    }
    for chunk in allowed4.chunks(WIN_CHUNK) {
        push_icmp("out", "icmpv4", &WIN_ICMPV4_BLOCKED, chunk.to_vec(), vec![], vec![]);
    }
    for chunk in allowed6.chunks(WIN_CHUNK) {
        push_icmp("out", "icmpv6", &WIN_ICMPV6_BLOCKED, chunk.to_vec(), vec![], vec![]);
    }
    // Out: DHCP's broadcast only to its port; to link-local and multicast
    // addresses only DHCPv6, ICMPv6 (neighbour discovery) and DNS to a
    // link-local resolver the system is configured with
    push!(
        "out",
        "udp",
        vec!["255.255.255.255".to_owned()],
        ports_complement(&[67].into_iter().collect()),
        vec![],
    );
    let local_resolvers: Vec<(u128, u128)> = ports
        .keys()
        .filter_map(|a| match a {
            IpAddr::V6(a) if (u128::from(*a) >= link_local.0 && u128::from(*a) <= link_local.1) => {
                Some((u128::from(*a), u128::from(*a)))
            }
            _ => None,
        })
        .collect();
    let local6 = ranges_text(&subtract(&[link_local, multicast6], &local_resolvers), true);
    push!("out", "tcp", local6.clone(), vec![], vec![]);
    push!("out", "udp", local6.clone(), ports_complement(&[547].into_iter().collect()), vec![]);
    // In: no new connections, except DHCP's answers; of ICMP only error
    // messages (path MTU discovery) and, on the local link, neighbour
    // discovery; no other protocol
    push!("in", "tcp", vec![], vec![], vec![]);
    push!("in", "udp", vec![], vec![], ports_complement(&[68, 546].into_iter().collect()));
    push_icmp("in", "icmpv4", &WIN_ICMPV4_BLOCKED, vec![], vec![], vec![]);
    push_icmp("in", "icmpv6", &WIN_ICMPV6_BLOCKED, vec![], vec![], vec![]);
    let not_local6 = ranges_text(&complement(&[link_local, multicast6], u128::MAX), true);
    push_icmp("in", "icmpv6", &WIN_ICMPV6_LOCAL_ONLY, not_local6, vec![], vec![]);
    for p in WIN_OTHER_PROTOCOLS {
        push!("in", &p.to_string(), vec![], vec![], vec![]);
    }
    rules
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Plan {
        let t = |addr: &str, port, tcp| Target { addr: addr.parse().unwrap(), port, tcp };
        Plan {
            targets: [
                t("192.0.2.10", 443, true),
                t("192.0.2.10", 21116, true),
                t("192.0.2.10", 21116, false),
                t("198.51.100.20", 21117, true),
                t("2001:db8::10", 443, true),
            ]
            .into_iter()
            .collect(),
            resolvers: ["192.0.2.53".parse().unwrap()].into_iter().collect(),
        }
    }

    #[test]
    fn the_nftables_table_for_an_allow_list() {
        let expected = "\
table inet neodesk_isolation
delete table inet neodesk_isolation
table inet neodesk_isolation {
\tchain input {
\t\ttype filter hook input priority filter - 10; policy drop;
\t\tiif \"lo\" accept
\t\tct state established,related accept
\t\tudp sport 67 udp dport 68 accept
\t\tudp sport 547 udp dport 546 accept
\t\ticmpv6 type { nd-router-solicit, nd-router-advert, nd-neighbor-solicit, nd-neighbor-advert, nd-redirect } accept
\t}
\tchain output {
\t\ttype filter hook output priority filter - 10; policy drop;
\t\toif \"lo\" accept
\t\tudp sport 68 udp dport 67 accept
\t\tudp sport 546 udp dport 547 accept
\t\ticmpv6 type { nd-router-solicit, nd-router-advert, nd-neighbor-solicit, nd-neighbor-advert, nd-redirect } accept
\t\tip daddr 192.0.2.10 tcp dport 443 accept
\t\tip daddr 192.0.2.10 udp dport 21116 accept
\t\tip daddr 192.0.2.10 tcp dport 21116 accept
\t\tip daddr 192.0.2.53 udp dport 53 accept
\t\tip daddr 192.0.2.53 tcp dport 53 accept
\t\tip daddr 198.51.100.20 tcp dport 21117 accept
\t\tip6 daddr 2001:db8::10 tcp dport 443 accept
\t}
\tchain forward {
\t\ttype filter hook forward priority filter - 10; policy drop;
\t}
}
";
        assert_eq!(nftables(&plan()), expected);
    }

    #[test]
    fn the_pf_anchor_for_an_allow_list() {
        let expected = "\
pass quick on lo0 all
pass out quick inet proto udp from any port 68 to any port 67
pass in quick inet proto udp from any port 67 to any port 68
pass out quick inet6 proto udp from any port 546 to any port 547
pass in quick inet6 proto udp from any port 547 to any port 546
pass quick inet6 proto icmp6 icmp6-type { routersol, routeradv, neighbrsol, neighbradv, redir }
pass out quick inet proto tcp to 192.0.2.10 port 443 keep state
pass out quick inet proto udp to 192.0.2.10 port 21116 keep state
pass out quick inet proto tcp to 192.0.2.10 port 21116 keep state
pass out quick inet proto udp to 192.0.2.53 port 53 keep state
pass out quick inet proto tcp to 192.0.2.53 port 53 keep state
pass out quick inet proto tcp to 198.51.100.20 port 21117 keep state
pass out quick inet6 proto tcp to 2001:db8::10 port 443 keep state
block drop quick all
";
        assert_eq!(pf(&plan()), expected);
    }

    /// The Windows rules for the sample list, one per line, as
    /// `testdata/windows-rules.txt` has them for review. Written again with
    /// ND_WRITE_RULES=1.
    #[test]
    fn the_windows_rules_for_an_allow_list() {
        let text: String = windows(&plan(), 3).iter().map(|r| r.text() + "\n").collect();
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/response/testdata/windows-rules.txt");
        if std::env::var("ND_WRITE_RULES").is_ok() {
            std::fs::write(&file, &text).unwrap();
        }
        assert_eq!(text, std::fs::read_to_string(&file).unwrap());
        // A loopback address of the device's own configuration gets no
        // rule: loopback stays open
        let mut with_loopback = plan();
        with_loopback.targets.insert(Target { addr: "127.0.0.1".parse().unwrap(), port: 21116, tcp: true });
        assert_eq!(windows(&with_loopback, 3), windows(&plan(), 3));
        // Every rule NeoDesk adds carries its prefix and blocks
        for rule in windows(&plan(), 3) {
            assert!(rule.name.starts_with(WIN_PREFIX));
            assert!(rule.powershell().contains("$r.Action = 0;"));
            assert!(rule.powershell().contains("$r.Grouping = 'NeoDesk isolation';"));
        }
    }

    /// Runs `script` as root of a new user and network namespace: the
    /// rules load into the real tools without touching this computer's
    /// firewall. None where the system allows no such namespace.
    #[cfg(target_os = "linux")]
    fn in_namespace(script: &str, files: &[(&str, String)]) -> Option<(bool, String)> {
        let works = |cmd: &[&str]| {
            matches!(std::process::Command::new(cmd[0]).args(&cmd[1..]).status(), Ok(s) if s.success())
        };
        // A user namespace where the system allows one, else root (CI's
        // passwordless sudo) in a new network namespace only
        let prefix: Vec<&str> = if works(&["unshare", "-rn", "true"]) {
            vec!["unshare", "-rn"]
        } else if works(&["sudo", "-n", "unshare", "-n", "true"]) {
            vec!["sudo", "-n", "unshare", "-n"]
        } else {
            // CI (GitHub sets CI) must run them: a skip there would hide them
            assert!(std::env::var_os("CI").is_none(), "CI can't make a network namespace for the rule tests");
            eprintln!("skipped: no network namespace here");
            return None;
        };
        let dir = std::env::temp_dir().join(format!("nd-rules-{}-{}", std::process::id(), files.len()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let out = std::process::Command::new(prefix[0])
            .args(&prefix[1..])
            .args(["sh", "-eu", "-c", script])
            .current_dir(&dir)
            .output()
            .unwrap();
        std::fs::remove_dir_all(&dir).ok();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        Some((out.status.success(), text))
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn nftables_loads_the_table_and_the_removal_takes_only_it() {
        if !std::path::Path::new("/usr/sbin/nft").exists() {
            assert!(std::env::var_os("CI").is_none(), "nft must be installed in CI for the rule tests");
            eprintln!("skipped: nft is not installed");
            return;
        }
        let script = "\
nft -f other.nft
nft -f rules.nft
nft -f rules.nft
nft list table inet neodesk_isolation > listed
grep -q 'policy drop' listed
grep -q 'ip daddr 192.0.2.10 tcp dport 443 accept' listed
nft -f removal.nft
nft -f removal.nft
nft list tables
";
        let files = [
            ("other.nft", "table inet other_product {\n\tchain out {\n\t\ttype filter hook output priority 0; policy accept;\n\t}\n}\n".to_owned()),
            ("rules.nft", nftables(&plan())),
            ("removal.nft", nftables_removal()),
        ];
        let Some((ok, out)) = in_namespace(script, &files) else { return };
        assert!(ok, "{out}");
        // Only the other product's table is left
        assert_eq!(out.trim(), "table inet other_product");
    }

    #[test]
    fn a_link_local_resolver_keeps_dns_on_windows() {
        let mut p = plan();
        p.resolvers.insert("fe80::53".parse().unwrap());
        let rules = windows(&p, 1);
        let local: Vec<&WinRule> = rules
            .iter()
            .filter(|r| r.dir == "out" && r.remote_ip.iter().any(|ip| ip.starts_with("fe80::-")))
            .collect();
        assert_eq!(local.len(), 2, "{local:?}");
        for r in local {
            // The resolver is out of the link-local block, the rest stays in
            assert_eq!(r.remote_ip[0], "fe80::-fe80::52", "{}", r.text());
            assert!(r.remote_ip[1].starts_with("fe80::54-febf:"), "{}", r.text());
        }
        // Its own rules keep port 53 open and block the others
        assert!(rules.iter().any(|r| r.protocol == "udp"
            && r.remote_ip.contains(&"fe80::53".to_owned())
            && r.remote_port == vec!["1-52".to_owned(), "54-65535".to_owned()]));
    }

    #[test]
    fn a_windows_rule_goes_in_through_com_as_written() {
        let rules = windows(&plan(), 3);
        let icmp = rules.iter().find(|r| r.protocol == "icmpv4" && r.dir == "in").unwrap();
        assert_eq!(
            icmp.powershell(),
            format!(
                "$r = New-Object -ComObject HNetCfg.FWRule; $r.Name = '{}'; $r.Grouping = 'NeoDesk isolation'; \
                 $r.Direction = 1; $r.Action = 0; $r.Protocol = 1; $r.IcmpTypesAndCodes = '0:*,5:*,8:*,9:*,10:*,13:*,14:*,15:*,16:*,17:*,18:*'; \
                 $r.Profiles = 2147483647; $r.Enabled = $true; $fw.Rules.Add($r)",
                icmp.name
            )
        );
        let tcp = rules.iter().find(|r| r.protocol == "tcp" && r.remote_ip == vec!["192.0.2.10".to_owned()]).unwrap();
        assert!(tcp.powershell().contains("$r.Direction = 2; $r.Action = 0; $r.Protocol = 6; $r.RemoteAddresses = '192.0.2.10'; $r.RemotePorts = '1-442,444-21115,21117-65535';"));
    }

    #[test]
    fn subtract_takes_single_addresses_out_of_ranges() {
        assert_eq!(subtract(&[(0, 9)], &[(3, 3), (9, 9)]), vec![(0, 2), (4, 8)]);
        assert_eq!(subtract(&[(0, 9)], &[(0, 0)]), vec![(1, 9)]);
        assert_eq!(subtract(&[(0, 9)], &[(20, 20)]), vec![(0, 9)]);
        assert_eq!(subtract(&[(5, u128::MAX)], &[(u128::MAX, u128::MAX)]), vec![(5, u128::MAX - 1)]);
    }

    #[test]
    fn complement_covers_the_rest_and_nothing_taken() {
        assert_eq!(complement(&[(0, 9)], 9), vec![]);
        assert_eq!(complement(&[], 9), vec![(0, 9)]);
        assert_eq!(complement(&[(3, 4), (2, 3), (9, 9)], 9), vec![(0, 1), (5, 8)]);
        assert_eq!(complement(&[(0, 0)], u128::MAX), vec![(1, u128::MAX)]);
    }

    #[test]
    fn many_addresses_split_into_rules_the_firewall_takes() {
        let mut p = Plan::default();
        for i in 0..500u32 {
            p.targets.insert(Target {
                addr: IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + i * 2)),
                port: 443,
                tcp: true,
            });
        }
        let rules = windows(&p, 1);
        assert!(rules.iter().all(|r| r.remote_ip.len() <= WIN_CHUNK));
        let out_any: usize = rules
            .iter()
            .filter(|r| r.protocol == "any")
            .map(|r| r.remote_ip.len())
            .sum();
        assert!(out_any > 500);
    }
}
