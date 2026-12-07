//! The isolation on the computer: resolves the allow list, reads the
//! system's DNS resolvers and hands the rules of rules.rs to the
//! platform's own tool. Every program runs with fixed arguments and the
//! rules on its standard input; host names and the server's text never
//! reach a command line, only addresses the device resolved and numbers.

use std::collections::BTreeSet;
use std::io::Write;
use std::net::{IpAddr, ToSocketAddrs};
use std::process::{Command, Stdio};

use hbb_common::log;

use super::rules::{self, Plan, Target};
use super::state::{Enforcer, FwError};
use super::wire::{code, AllowList, Port};

/// Runs `program` with `args`, `input` on its standard input. Ok is its
/// standard output; Err a short text with its exit and error output.
fn run(program: &str, args: &[&str], input: Option<&str>) -> Result<String, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().map_err(|err| format!("{program}: {err}"))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin
            .write_all(text.as_bytes())
            .map_err(|err| format!("{program}: {err}"))?;
    }
    let out = child.wait_with_output().map_err(|err| format!("{program}: {err}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!(
            "{program} exited with {}: {}",
            out.status.code().unwrap_or(-1),
            err.trim().chars().take(160).collect::<String>()
        ))
    }
}

#[cfg(target_os = "linux")]
fn find(names: &[&str]) -> Option<String> {
    for dir in ["/usr/sbin", "/sbin", "/usr/bin", "/bin"] {
        for name in names {
            let path = format!("{dir}/{name}");
            if std::path::Path::new(&path).exists() {
                return Some(path);
            }
        }
    }
    None
}

/// Whether nftables works on this computer: `nft` lists the tables. Asked
/// again at most every five minutes.
#[cfg(target_os = "linux")]
fn nftables_works() -> bool {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, works)) = *last {
        if at.elapsed() < Duration::from_secs(300) {
            return works;
        }
    }
    let works = find(&["nft"]).map_or(false, |nft| run(&nft, &["list", "tables"], None).is_ok());
    *last = Some((Instant::now(), works));
    works
}

/// Whether this platform and these rights can isolate: the Windows
/// service, and root on Linux with working nftables. iptables isn't used:
/// a rule another product inserts above NeoDesk's jump would pass it.
pub fn available() -> bool {
    if !crate::fleet::host_is_elevated() {
        return false;
    }
    #[cfg(target_os = "linux")]
    let tool = nftables_works();
    #[cfg(windows)]
    let tool = true;
    #[cfg(not(any(target_os = "linux", windows)))]
    let tool = false;
    tool
}

/// The rule script the oneshot unit `neodesk-isolation.service` loads at
/// boot, before any interface comes up (packaging/headless): the same text
/// the service applies, written on every apply and removed on every
/// release. Root only.
#[cfg(target_os = "linux")]
pub const BOOT_SCRIPT: &str = "/var/lib/neodesk/isolation.nft";

/// The ports of a role in the server's list; what the device's own
/// configuration of that role gets.
fn role_ports(allow: &AllowList, role: &str, default: &[Port]) -> Vec<Port> {
    let mut ports: BTreeSet<Port> = allow
        .entries
        .iter()
        .filter(|e| e.role == role)
        .flat_map(|e| e.ports.iter().copied())
        .collect();
    if ports.is_empty() {
        ports.extend(default.iter().copied());
    }
    ports.into_iter().collect()
}

/// The host and port of a server address as the settings hold it
/// ("host", "host:port", "[v6]:port", "https://host:port/path").
pub fn host_port(address: &str) -> Option<(String, Option<u16>)> {
    let mut rest = address.trim();
    let mut scheme_port = None;
    for (scheme, port) in [("https://", 443u16), ("http://", 80), ("wss://", 443), ("ws://", 80)] {
        if let Some(r) = rest.strip_prefix(scheme) {
            rest = r;
            scheme_port = Some(port);
        }
    }
    let rest = rest.split('/').next().unwrap_or("");
    if rest.is_empty() {
        return None;
    }
    let (host, port) = if let Some(v6) = rest.strip_prefix('[') {
        let (host, after) = v6.split_once(']')?;
        (host.to_owned(), after.strip_prefix(':').and_then(|p| p.parse().ok()))
    } else if rest.matches(':').count() == 1 {
        let (h, p) = rest.split_once(':')?;
        (h.to_owned(), p.parse().ok())
    } else {
        (rest.to_owned(), None)
    };
    if !super::wire::host_ok(&host) {
        return None;
    }
    Some((host.to_lowercase(), port.or(scheme_port)))
}

/// The device's own servers by role, with the ports to allow (wire format
/// 5.3: "the device adds its own configuration on top").
fn own_entries(allow: &AllowList) -> Vec<(String, Vec<Port>)> {
    use hbb_common::config::Config;
    let tcp = |port| Port { port, tcp: true };
    let udp = |port| Port { port, tcp: false };
    let mut out = Vec::new();
    let api = crate::common::get_api_server(
        Config::get_option("api-server"),
        Config::get_option("custom-rendezvous-server"),
    );
    if let Some((host, port)) = host_port(&api) {
        let mut ports = role_ports(allow, "api", &[]);
        if let Some(port) = port {
            ports.push(tcp(port));
        }
        if ports.is_empty() {
            ports.push(tcp(443));
        }
        out.push((host, ports));
    }
    let id_server = Config::get_option("custom-rendezvous-server");
    if let Some((host, port)) = host_port(&id_server) {
        let p = port.unwrap_or(hbb_common::config::RENDEZVOUS_PORT as u16);
        let mut ports = role_ports(allow, "signal", &[]);
        ports.extend([tcp(p), udp(p), tcp(p.wrapping_sub(1))]);
        out.push((host, ports));
    }
    let relay = Config::get_option("relay-server");
    if let Some((host, port)) = host_port(&relay) {
        let mut ports = role_ports(allow, "relay", &[]);
        ports.push(tcp(port.unwrap_or(hbb_common::config::RELAY_PORT as u16)));
        out.push((host, ports));
    }
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    if let Some((host, port)) = crate::fleet::wazuh::managed_manager() {
        let mut ports = role_ports(allow, "wazuh_manager", &[]);
        ports.push(tcp(port));
        out.push((host, ports));
    }
    out
}

fn resolve(host: &str) -> Vec<IpAddr> {
    if let Ok(addr) = host.parse::<IpAddr>() {
        return vec![addr];
    }
    match (host, 0u16).to_socket_addrs() {
        Ok(addrs) => {
            let mut out: Vec<IpAddr> = addrs.map(|a| a.ip()).collect();
            out.sort();
            out.dedup();
            out
        }
        Err(_) => Vec::new(),
    }
}

/// The `nameserver` lines of a resolv.conf.
pub fn resolv_conf_servers(text: &str) -> Vec<IpAddr> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            (words.next() == Some("nameserver"))
                .then(|| words.next())
                .flatten()
                .and_then(|addr| addr.split('%').next())
                .and_then(|addr| addr.parse().ok())
        })
        .collect()
}

/// The addresses in a Windows registry value of name servers ("a b" or
/// "a,b").
pub fn registry_servers(text: &str) -> Vec<IpAddr> {
    text.split(|c: char| c == ',' || c == ' ' || c == '\0')
        .filter_map(|addr| addr.trim().parse().ok())
        .collect()
}

/// The DNS resolvers the system is configured with now.
pub fn system_resolvers() -> BTreeSet<IpAddr> {
    let mut out = BTreeSet::new();
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        // systemd-resolved's own file names the upstream servers behind
        // its stub on 127.0.0.53
        for path in ["/etc/resolv.conf", "/run/systemd/resolve/resolv.conf", "/run/NetworkManager/resolv.conf"] {
            if let Ok(text) = std::fs::read_to_string(path) {
                out.extend(resolv_conf_servers(&text));
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let Ok(text) = run("/usr/sbin/scutil", &["--dns"], None) {
        for line in text.lines() {
            if let Some((key, value)) = line.split_once(':') {
                if key.trim().starts_with("nameserver[") {
                    if let Ok(addr) = value.trim().parse() {
                        out.insert(addr);
                    }
                }
            }
        }
    }
    #[cfg(windows)]
    {
        use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        for base in [
            r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces",
            r"SYSTEM\CurrentControlSet\Services\Tcpip6\Parameters\Interfaces",
        ] {
            let Ok(interfaces) = hklm.open_subkey(base) else { continue };
            for name in interfaces.enum_keys().flatten() {
                let Ok(key) = interfaces.open_subkey(&name) else { continue };
                for value in ["NameServer", "DhcpNameServer"] {
                    if let Ok(text) = key.get_value::<String, _>(value) {
                        out.extend(registry_servers(&text));
                    }
                }
            }
        }
    }
    out.retain(|addr| !addr.is_unspecified());
    out
}

/// The firewall of this computer.
#[derive(Default)]
pub struct System {
    #[cfg(target_os = "macos")]
    pf_token: Option<String>,
}

impl Enforcer for System {
    fn plan(&mut self, allow: &AllowList, keep: &BTreeSet<Target>, resolve_names: bool) -> Result<Plan, FwError> {
        if !available() {
            return Err((
                if crate::fleet::host_is_elevated() { code::FIREWALL_UNAVAILABLE } else { code::NOT_ELEVATED },
                "This device can't isolate itself.".to_owned(),
            ));
        }
        let mut targets = keep.clone();
        let mut entries: Vec<(String, Vec<Port>, bool)> = allow
            .entries
            .iter()
            .map(|e| (e.host.clone(), e.ports.clone(), matches!(e.role.as_str(), "api" | "signal")))
            .collect();
        for (host, ports) in own_entries(allow) {
            entries.push((host, ports, false));
        }
        for (host, ports, required) in entries {
            let is_literal = host.parse::<IpAddr>().is_ok();
            if !resolve_names && !is_literal {
                continue;
            }
            let addrs = resolve(&host);
            if addrs.is_empty() && required {
                return Err((code::SERVER_UNRESOLVED, "The NeoDesk server's name did not resolve.".to_owned()));
            }
            for addr in addrs {
                for p in &ports {
                    targets.insert(Target { addr, port: p.port, tcp: p.tcp });
                }
            }
        }
        Ok(Plan { targets, resolvers: system_resolvers() })
    }

    fn isolate(&mut self, plan: &Plan) -> Result<(), FwError> {
        let result = self.isolate_platform(plan);
        if let Err((c, message)) = &result {
            log::error!("response: isolation not applied ({c}): {message}");
            if let Err(err) = self.release() {
                log::error!("response: removing the partial rules failed: {err}");
            }
        }
        result
    }

    fn release(&mut self) -> Result<(), String> {
        self.release_platform()
    }

    fn rules_present(&mut self) -> bool {
        #[cfg(target_os = "linux")]
        let present = find(&["nft"])
            .map_or(false, |nft| run(&nft, &["list", "table", "inet", rules::NFT_TABLE], None).is_ok());
        #[cfg(windows)]
        let present = windows_rule_names().map_or(false, |names| !names.is_empty());
        #[cfg(not(any(target_os = "linux", windows)))]
        let present = false;
        present
    }
}

impl System {
    #[cfg(target_os = "linux")]
    fn isolate_platform(&mut self, plan: &Plan) -> Result<(), FwError> {
        let failed = |err: String| (code::FAILED, err);
        let Some(nft) = find(&["nft"]) else {
            return Err((code::FIREWALL_UNAVAILABLE, "nftables is not installed.".to_owned()));
        };
        let script = rules::nftables(plan);
        run(&nft, &["-f", "-"], Some(&script)).map_err(failed)?;
        // It must be there now
        run(&nft, &["list", "table", "inet", rules::NFT_TABLE], None).map_err(failed)?;
        // The same rules at the next boot, before the network
        let path = std::path::Path::new(BOOT_SCRIPT);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|err| failed(format!("{}: {err}", dir.display())))?;
        }
        super::write_private(path, script.as_bytes()).map_err(|err| failed(format!("{BOOT_SCRIPT}: {err}")))?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn release_platform(&mut self) -> Result<(), String> {
        // The boot script goes first: a reboot must not isolate again
        match std::fs::remove_file(BOOT_SCRIPT) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("{BOOT_SCRIPT}: {err}")),
        }
        if let Some(nft) = find(&["nft"]) {
            run(&nft, &["-f", "-"], Some(&rules::nftables_removal()))?;
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn isolate_platform(&mut self, plan: &Plan) -> Result<(), FwError> {
        let failed = |err: String| (code::FAILED, err);
        run("/sbin/pfctl", &["-a", rules::PF_ANCHOR, "-f", "-"], Some(&rules::pf(plan))).map_err(failed)?;
        if self.pf_token.is_none() {
            // pf with a reference of NeoDesk's own: the rules of the
            // system and of other programs stay as they are
            let out = run("/sbin/pfctl", &["-E"], None).map_err(failed)?;
            self.pf_token = out
                .lines()
                .find_map(|l| l.trim().strip_prefix("Token : ").map(|t| t.trim().to_owned()));
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn release_platform(&mut self) -> Result<(), String> {
        run("/sbin/pfctl", &["-a", rules::PF_ANCHOR, "-F", "all"], None)?;
        if let Some(token) = self.pf_token.take() {
            run("/sbin/pfctl", &["-X", &token], None)?;
        }
        Ok(())
    }

    #[cfg(windows)]
    fn isolate_platform(&mut self, plan: &Plan) -> Result<(), FwError> {
        if !windows_firewall_on() {
            return Err((
                code::FIREWALL_UNAVAILABLE,
                "Windows Firewall is off for a network profile or its service doesn't run.".to_owned(),
            ));
        }
        if windows_local_rules_ignored() {
            return Err((
                code::FIREWALL_UNAVAILABLE,
                "A policy keeps local firewall rules out of force (AllowLocalPolicyMerge).".to_owned(),
            ));
        }
        let generation = chrono::Utc::now().timestamp_millis() as u64;
        let set = rules::windows(plan, generation);
        let script: String = set.iter().map(|r| r.script_line() + "\n").collect();
        windows_netsh_script(&script).map_err(|err| (code::FAILED, err))?;
        // Rules that aren't in the active policy aren't an isolation: a
        // policy (Group Policy, MDM) can keep local rules out of force
        let prefix = format!("{}{generation}-", rules::WIN_PREFIX);
        let active = windows_active_rules(&prefix).map_err(|err| (code::FAILED, err))?;
        if active < set.len() {
            return Err((
                code::FIREWALL_UNAVAILABLE,
                format!("Only {active} of {} rules are in force in the active firewall policy.", set.len()),
            ));
        }
        // The new set is in force: the older sets go
        let old: Vec<String> = windows_rule_names()
            .map_err(|err| (code::FAILED, err))?
            .into_iter()
            .filter(|name| !name.starts_with(&prefix))
            .collect();
        windows_delete(&old).map_err(|err| (code::FAILED, err))?;
        Ok(())
    }

    #[cfg(windows)]
    fn release_platform(&mut self) -> Result<(), String> {
        let names: Vec<String> = windows_rule_names()?.into_iter().collect();
        windows_delete(&names)?;
        // They must be gone
        let left = windows_rule_names()?;
        if left.is_empty() {
            Ok(())
        } else {
            Err(format!("{} rules of NeoDesk's are still there", left.len()))
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    fn isolate_platform(&mut self, _plan: &Plan) -> Result<(), FwError> {
        Err((code::UNSUPPORTED_OS, "This platform can't isolate.".to_owned()))
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    fn release_platform(&mut self) -> Result<(), String> {
        Ok(())
    }
}

/// The names of NeoDesk's isolation rules in `netsh`'s listing. The labels
/// of the listing are in the system's language; the names are ours.
pub fn rule_names_in(listing: &str) -> BTreeSet<String> {
    listing
        .split_whitespace()
        .filter(|word| word.starts_with(rules::WIN_PREFIX))
        .map(str::to_owned)
        .collect()
}

/// The names of NeoDesk's rules; Err when the listing fails, which is
/// never taken for "none".
#[cfg(windows)]
fn windows_rule_names() -> Result<BTreeSet<String>, String> {
    run("netsh", &["advfirewall", "firewall", "show", "rule", "name=all"], None).map(|listing| rule_names_in(&listing))
}

/// Runs netsh commands from a script file in the service's own folder,
/// one process for a whole set of rules.
#[cfg(windows)]
fn windows_netsh_script(script: &str) -> Result<(), String> {
    let path = hbb_common::config::Config::path("isolation.netsh");
    super::write_private(&path, script.as_bytes()).map_err(|err| format!("{}: {err}", path.display()))?;
    let path_text = path.to_string_lossy().into_owned();
    let result = run("netsh", &["-f", &path_text], None);
    std::fs::remove_file(&path).ok();
    result.map(|_| ())
}

#[cfg(windows)]
fn windows_delete(names: &[String]) -> Result<(), String> {
    if names.is_empty() {
        return Ok(());
    }
    // Only names of NeoDesk's own reach here
    let script: String = names
        .iter()
        .filter(|name| name.starts_with(rules::WIN_PREFIX))
        .map(|name| format!("advfirewall firewall delete rule name={name}\n"))
        .collect();
    windows_netsh_script(&script)
}

/// How many of NeoDesk's rules whose names start with `prefix` are
/// enabled in the active policy store, the rules Windows enforces.
#[cfg(windows)]
fn windows_active_rules(prefix: &str) -> Result<usize, String> {
    // The prefix is NeoDesk's name and a number
    debug_assert!(prefix.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    let script = format!(
        "@(Get-NetFirewallRule -PolicyStore ActiveStore -ErrorAction Stop | Where-Object {{ $_.DisplayName -like '{prefix}*' -and $_.Enabled -eq 'True' -and $_.Action -eq 'Block' }}).Count"
    );
    let out = run("powershell", &["-NoProfile", "-NonInteractive", "-Command", &script], None)?;
    out.trim().parse().map_err(|_| format!("unexpected count: {}", out.trim()))
}

/// Whether a policy keeps local firewall rules out of force for a profile
/// (Group Policy "Apply local firewall rules: No").
#[cfg(windows)]
fn windows_local_rules_ignored() -> bool {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    ["DomainProfile", "PrivateProfile", "PublicProfile"].iter().any(|profile| {
        hklm.open_subkey(format!(r"SOFTWARE\Policies\Microsoft\WindowsFirewall\{profile}"))
            .ok()
            .and_then(|key| key.get_value::<u32, _>("AllowLocalPolicyMerge").ok())
            == Some(0)
    })
}

/// Whether Windows Firewall filters on every network profile: its service
/// runs and no profile is switched off, by the policy or locally. When
/// another product took over the firewall, Windows turns the profiles off
/// and the device refuses to isolate (`firewall_unavailable`).
#[cfg(windows)]
fn windows_firewall_on() -> bool {
    use windows_service::{
        service::{ServiceAccess, ServiceState},
        service_manager::{ServiceManager, ServiceManagerAccess},
    };
    let running = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .and_then(|manager| manager.open_service("MpsSvc", ServiceAccess::QUERY_STATUS))
        .and_then(|service| service.query_status())
        .map_or(false, |status| status.current_state == ServiceState::Running);
    if !running {
        return false;
    }
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let read = |path: &str| -> Option<u32> { hklm.open_subkey(path).ok()?.get_value("EnableFirewall").ok() };
    [
        ("DomainProfile", "DomainProfile"),
        ("StandardProfile", "PrivateProfile"),
        ("PublicProfile", "PublicProfile"),
    ]
    .iter()
    .all(|(local, policy)| {
        let policy = read(&format!(r"SOFTWARE\Policies\Microsoft\WindowsFirewall\{policy}"));
        let local = read(&format!(
            r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\{local}"
        ));
        policy.or(local).unwrap_or(1) == 1
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_addresses_give_host_and_port() {
        assert_eq!(host_port("desk.example.com"), Some(("desk.example.com".into(), None)));
        assert_eq!(host_port("Desk.Example.com:21116"), Some(("desk.example.com".into(), Some(21116))));
        assert_eq!(host_port("https://desk.example.com/api"), Some(("desk.example.com".into(), Some(443))));
        assert_eq!(host_port("http://192.0.2.1:21114"), Some(("192.0.2.1".into(), Some(21114))));
        assert_eq!(host_port("[2001:db8::1]:21116"), Some(("2001:db8::1".into(), Some(21116))));
        assert_eq!(host_port(""), None);
        assert_eq!(host_port("bad host;rm"), None);
    }

    #[test]
    fn resolvers_come_from_resolv_conf_and_the_registry() {
        let text = "# comment\nnameserver 127.0.0.53\nnameserver fe80::1%eth0\nsearch example.com\nnameserver bogus\n";
        assert_eq!(
            resolv_conf_servers(text),
            vec!["127.0.0.53".parse::<IpAddr>().unwrap(), "fe80::1".parse().unwrap()]
        );
        assert_eq!(
            registry_servers("192.0.2.53 192.0.2.54,2001:db8::53"),
            vec![
                "192.0.2.53".parse::<IpAddr>().unwrap(),
                "192.0.2.54".parse().unwrap(),
                "2001:db8::53".parse().unwrap()
            ]
        );
    }

    #[test]
    fn the_removal_finds_only_neodesks_rules_in_a_listing() {
        let listing = "\
Regelname:                            NeoDesk-isolation-17-1
Richtung:                             Out
Rule Name:                            NeoDesk-isolation-17-12
Rule Name:                            Remote Desktop - User Mode (TCP-In)
Rule Name:                            NeoDesk-isolationist
Rule Name:                            NeoDesk
";
        let names: Vec<String> = rule_names_in(listing).into_iter().collect();
        assert_eq!(names, vec!["NeoDesk-isolation-17-1", "NeoDesk-isolation-17-12"]);
    }
}
