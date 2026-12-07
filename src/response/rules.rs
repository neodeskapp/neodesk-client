//! The isolation's firewall rules as text, per platform, for a resolved
//! allow list ([`Plan`]). Nothing here runs a program: firewall.rs hands
//! the text to the platform's tool. Every object the rules create carries
//! NeoDesk's own name, so the removal takes exactly those and nothing else:
//!
//! - Linux, nftables: the table `inet neodesk_isolation`.
//! - Linux, iptables: the chains `NEODESK_ISO_IN`, `NEODESK_ISO_OUT` and
//!   `NEODESK_ISO_FWD` (IPv4 and IPv6) and one jump to each from INPUT,
//!   OUTPUT and FORWARD.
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
pub const IPT_CHAINS: [(&str, &str); 3] = [
    ("INPUT", "NEODESK_ISO_IN"),
    ("OUTPUT", "NEODESK_ISO_OUT"),
    ("FORWARD", "NEODESK_ISO_FWD"),
];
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

/// The iptables-restore input (with --noflush) of one family: declares and
/// so flushes NeoDesk's chains and fills them, in one commit. The jumps
/// from the built-in chains are added apart (firewall.rs), once.
pub fn iptables(plan: &Plan, v6: bool) -> String {
    let mut out = String::from("*filter\n");
    for (_, chain) in IPT_CHAINS {
        out.push_str(&format!(":{chain} - [0:0]\n"));
    }
    let (inc, outc, fwd) = (IPT_CHAINS[0].1, IPT_CHAINS[1].1, IPT_CHAINS[2].1);
    out.push_str(&format!("-A {inc} -i lo -j RETURN\n"));
    out.push_str(&format!("-A {inc} -m conntrack --ctstate ESTABLISHED,RELATED -j RETURN\n"));
    if v6 {
        out.push_str(&format!("-A {inc} -p udp --sport 547 --dport 546 -j RETURN\n"));
        for kind in ["133", "134", "135", "136", "137"] {
            out.push_str(&format!("-A {inc} -p ipv6-icmp --icmpv6-type {kind} -j RETURN\n"));
        }
    } else {
        out.push_str(&format!("-A {inc} -p udp --sport 67 --dport 68 -j RETURN\n"));
    }
    out.push_str(&format!("-A {inc} -j DROP\n"));
    out.push_str(&format!("-A {outc} -o lo -j RETURN\n"));
    if v6 {
        out.push_str(&format!("-A {outc} -p udp --sport 546 --dport 547 -j RETURN\n"));
        for kind in ["133", "134", "135", "136", "137"] {
            out.push_str(&format!("-A {outc} -p ipv6-icmp --icmpv6-type {kind} -j RETURN\n"));
        }
    } else {
        out.push_str(&format!("-A {outc} -p udp --sport 68 --dport 67 -j RETURN\n"));
    }
    for t in plan.all_targets() {
        if t.addr.is_ipv6() != v6 {
            continue;
        }
        out.push_str(&format!(
            "-A {outc} -d {} -p {} --dport {} -j RETURN\n",
            t.addr,
            proto(t.tcp),
            t.port
        ));
    }
    out.push_str(&format!("-A {outc} -j DROP\n"));
    out.push_str(&format!("-A {fwd} -j DROP\n"));
    out.push_str("COMMIT\n");
    out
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
    /// "any", "tcp", "udp", "icmpv4" or "icmpv6"
    pub protocol: &'static str,
    /// Remote addresses and ranges; empty for any.
    pub remote_ip: Vec<String>,
    /// Remote ports and ranges; empty for any.
    pub remote_port: Vec<String>,
    /// Local ports and ranges; empty for any.
    pub local_port: Vec<String>,
}

impl WinRule {
    /// The arguments of `netsh advfirewall firewall add rule`.
    pub fn netsh_args(&self) -> Vec<String> {
        let mut args: Vec<String> = ["advfirewall", "firewall", "add", "rule"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        args.push(format!("name={}", self.name));
        args.push(format!("dir={}", self.dir));
        args.push("action=block".to_owned());
        args.push("enable=yes".to_owned());
        args.push("profile=any".to_owned());
        args.push(format!("protocol={}", self.protocol));
        if !self.remote_ip.is_empty() {
            args.push(format!("remoteip={}", self.remote_ip.join(",")));
        }
        if !self.remote_port.is_empty() {
            args.push(format!("remoteport={}", self.remote_port.join(",")));
        }
        if !self.local_port.is_empty() {
            args.push(format!("localport={}", self.local_port.join(",")));
        }
        args
    }

    /// The rule as one line of text, for the tests and the log.
    pub fn text(&self) -> String {
        self.netsh_args()[4..].join(" ")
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
            // Port 0 isn't a port netsh takes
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
    let mut push = |dir: &'static str,
                    protocol: &'static str,
                    remote_ip: Vec<String>,
                    remote_port: Vec<String>,
                    local_port: Vec<String>| {
        n += 1;
        rules.push(WinRule {
            name: format!("{WIN_PREFIX}{generation}-{n}"),
            dir,
            protocol,
            remote_ip,
            remote_port,
            local_port,
        });
    };
    // Out: everything to every address that is not allowed
    let mut others = ranges_text(&complement(&taken4, u32::MAX as u128), false);
    others.extend(ranges_text(&complement(&taken6, u128::MAX), true));
    for chunk in others.chunks(WIN_CHUNK) {
        push("out", "any", chunk.to_vec(), vec![], vec![]);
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
            push("out", proto(tcp), chunk.to_vec(), blocked.clone(), vec![]);
        }
    }
    // Out: DHCP's broadcast only to its port; to link-local and multicast
    // addresses only DHCPv6 and ICMPv6 (neighbour discovery)
    push(
        "out",
        "udp",
        vec!["255.255.255.255".to_owned()],
        ports_complement(&[67].into_iter().collect()),
        vec![],
    );
    let local6 = ranges_text(&[link_local, multicast6], true);
    push("out", "tcp", local6.clone(), vec![], vec![]);
    push("out", "udp", local6.clone(), ports_complement(&[547].into_iter().collect()), vec![]);
    // In: no new connections, except DHCP's answers and ICMPv6 from the
    // local link
    push("in", "tcp", vec![], vec![], vec![]);
    push("in", "udp", vec![], vec![], ports_complement(&[68, 546].into_iter().collect()));
    push("in", "icmpv4", vec![], vec![], vec![]);
    let mut not_local6 = ranges_text(&complement(&[link_local, multicast6], u128::MAX), true);
    not_local6.retain(|r| !r.is_empty());
    push("in", "icmpv6", not_local6, vec![], vec![]);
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
    fn the_nftables_removal_takes_only_neodesks_table() {
        assert_eq!(
            nftables_removal(),
            "table inet neodesk_isolation\ndelete table inet neodesk_isolation\n"
        );
    }

    #[test]
    fn the_iptables_chains_for_an_allow_list() {
        let expected = "\
*filter
:NEODESK_ISO_IN - [0:0]
:NEODESK_ISO_OUT - [0:0]
:NEODESK_ISO_FWD - [0:0]
-A NEODESK_ISO_IN -i lo -j RETURN
-A NEODESK_ISO_IN -m conntrack --ctstate ESTABLISHED,RELATED -j RETURN
-A NEODESK_ISO_IN -p udp --sport 67 --dport 68 -j RETURN
-A NEODESK_ISO_IN -j DROP
-A NEODESK_ISO_OUT -o lo -j RETURN
-A NEODESK_ISO_OUT -p udp --sport 68 --dport 67 -j RETURN
-A NEODESK_ISO_OUT -d 192.0.2.10 -p tcp --dport 443 -j RETURN
-A NEODESK_ISO_OUT -d 192.0.2.10 -p udp --dport 21116 -j RETURN
-A NEODESK_ISO_OUT -d 192.0.2.10 -p tcp --dport 21116 -j RETURN
-A NEODESK_ISO_OUT -d 192.0.2.53 -p udp --dport 53 -j RETURN
-A NEODESK_ISO_OUT -d 192.0.2.53 -p tcp --dport 53 -j RETURN
-A NEODESK_ISO_OUT -d 198.51.100.20 -p tcp --dport 21117 -j RETURN
-A NEODESK_ISO_OUT -j DROP
-A NEODESK_ISO_FWD -j DROP
COMMIT
";
        assert_eq!(iptables(&plan(), false), expected);
        let v6 = iptables(&plan(), true);
        assert!(v6.contains("-A NEODESK_ISO_OUT -d 2001:db8::10 -p tcp --dport 443 -j RETURN\n"));
        assert!(!v6.contains("192.0.2.10"));
        assert!(v6.contains("--icmpv6-type 135"));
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

    #[test]
    fn the_windows_rules_for_an_allow_list() {
        let text: Vec<String> = windows(&plan(), 3).iter().map(WinRule::text).collect();
        let expected = vec![
            "name=NeoDesk-isolation-3-1 dir=out action=block enable=yes profile=any protocol=any \
remoteip=0.0.0.0-126.255.255.255,128.0.0.0-192.0.2.9,192.0.2.11-192.0.2.52,192.0.2.54-198.51.100.19,\
198.51.100.21-255.255.255.254,::,::2-2001:db8::f,2001:db8::11-fe7f:ffff:ffff:ffff:ffff:ffff:ffff:ffff,\
fec0::-feff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            "name=NeoDesk-isolation-3-2 dir=out action=block enable=yes profile=any protocol=udp \
remoteip=192.0.2.10 remoteport=1-21115,21117-65535",
            "name=NeoDesk-isolation-3-3 dir=out action=block enable=yes profile=any protocol=udp \
remoteip=192.0.2.53 remoteport=1-52,54-65535",
            "name=NeoDesk-isolation-3-4 dir=out action=block enable=yes profile=any protocol=udp \
remoteip=198.51.100.20,2001:db8::10 remoteport=1-65535",
            "name=NeoDesk-isolation-3-5 dir=out action=block enable=yes profile=any protocol=tcp \
remoteip=198.51.100.20 remoteport=1-21116,21118-65535",
            "name=NeoDesk-isolation-3-6 dir=out action=block enable=yes profile=any protocol=tcp \
remoteip=192.0.2.10 remoteport=1-442,444-21115,21117-65535",
            "name=NeoDesk-isolation-3-7 dir=out action=block enable=yes profile=any protocol=tcp \
remoteip=2001:db8::10 remoteport=1-442,444-65535",
            "name=NeoDesk-isolation-3-8 dir=out action=block enable=yes profile=any protocol=tcp \
remoteip=192.0.2.53 remoteport=1-52,54-65535",
            "name=NeoDesk-isolation-3-9 dir=out action=block enable=yes profile=any protocol=udp \
remoteip=255.255.255.255 remoteport=1-66,68-65535",
            "name=NeoDesk-isolation-3-10 dir=out action=block enable=yes profile=any protocol=tcp \
remoteip=fe80::-febf:ffff:ffff:ffff:ffff:ffff:ffff:ffff,ff00::-ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            "name=NeoDesk-isolation-3-11 dir=out action=block enable=yes profile=any protocol=udp \
remoteip=fe80::-febf:ffff:ffff:ffff:ffff:ffff:ffff:ffff,ff00::-ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff \
remoteport=1-546,548-65535",
            "name=NeoDesk-isolation-3-12 dir=in action=block enable=yes profile=any protocol=tcp",
            "name=NeoDesk-isolation-3-13 dir=in action=block enable=yes profile=any protocol=udp \
localport=1-67,69-545,547-65535",
            "name=NeoDesk-isolation-3-14 dir=in action=block enable=yes profile=any protocol=icmpv4",
            "name=NeoDesk-isolation-3-15 dir=in action=block enable=yes profile=any protocol=icmpv6 \
remoteip=::-fe7f:ffff:ffff:ffff:ffff:ffff:ffff:ffff,fec0::-feff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
        ];
        assert_eq!(text, expected);
        // A loopback address of the device's own configuration gets no
        // rule: loopback stays open
        let mut with_loopback = plan();
        with_loopback.targets.insert(Target { addr: "127.0.0.1".parse().unwrap(), port: 21116, tcp: true });
        assert_eq!(windows(&with_loopback, 3), windows(&plan(), 3));
        // Every rule NeoDesk adds carries its prefix and blocks
        for rule in windows(&plan(), 3) {
            assert!(rule.name.starts_with(WIN_PREFIX));
            assert!(rule.netsh_args().contains(&"action=block".to_owned()));
        }
    }

    /// Runs `script` as root of a new user and network namespace: the
    /// rules load into the real tools without touching this computer's
    /// firewall. None where the system allows no such namespace.
    #[cfg(target_os = "linux")]
    fn in_namespace(script: &str, files: &[(&str, String)]) -> Option<(bool, String)> {
        let probe = std::process::Command::new("unshare").args(["-rn", "true"]).status();
        if !matches!(probe, Ok(s) if s.success()) {
            eprintln!("skipped: no user and network namespace here");
            return None;
        }
        let dir = std::env::temp_dir().join(format!("nd-rules-{}-{}", std::process::id(), files.len()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let out = std::process::Command::new("unshare")
            .args(["-rn", "sh", "-eu", "-c", script])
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

    #[cfg(target_os = "linux")]
    #[test]
    fn iptables_loads_the_chains_and_the_removal_takes_only_them() {
        if !std::path::Path::new("/usr/sbin/iptables-restore").exists() {
            eprintln!("skipped: iptables is not installed");
            return;
        }
        // The commands of firewall.rs, in the same order
        let script = "\
iptables -w -N OTHER_PRODUCT
iptables -w -A INPUT -j OTHER_PRODUCT
iptables-restore -n < rules4
for pair in INPUT:NEODESK_ISO_IN OUTPUT:NEODESK_ISO_OUT FORWARD:NEODESK_ISO_FWD; do
  b=${pair%%:*}; c=${pair#*:}
  iptables -w -C $b -j $c 2>/dev/null || iptables -w -I $b 1 -j $c
done
iptables-restore -n < rules4
iptables -w -S OUTPUT | grep -c NEODESK_ISO_OUT > jumps
test $(cat jumps) = 1
iptables -w -S NEODESK_ISO_OUT | grep -q -- '-d 192.0.2.10/32 -p tcp -m tcp --dport 443 -j RETURN'
for pair in INPUT:NEODESK_ISO_IN OUTPUT:NEODESK_ISO_OUT FORWARD:NEODESK_ISO_FWD; do
  b=${pair%%:*}; c=${pair#*:}
  while iptables -w -D $b -j $c 2>/dev/null; do :; done
  iptables -w -F $c; iptables -w -X $c
done
iptables -w -S
";
        let files = [("rules4", iptables(&plan(), false))];
        let Some((ok, out)) = in_namespace(script, &files) else { return };
        assert!(ok, "{out}");
        assert!(!out.contains("NEODESK"), "{out}");
        assert!(out.contains("-N OTHER_PRODUCT") && out.contains("-A INPUT -j OTHER_PRODUCT"), "{out}");
    }

    #[test]
    fn complement_covers_the_rest_and_nothing_taken() {
        assert_eq!(complement(&[(0, 9)], 9), vec![]);
        assert_eq!(complement(&[], 9), vec![(0, 9)]);
        assert_eq!(complement(&[(3, 4), (2, 3), (9, 9)], 9), vec![(0, 1), (5, 8)]);
        assert_eq!(complement(&[(0, 0)], u128::MAX), vec![(1, u128::MAX)]);
    }

    #[test]
    fn many_addresses_split_into_rules_netsh_takes() {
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
