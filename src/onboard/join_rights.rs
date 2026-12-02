//! Who may point a computer at another server with `--join`: the rule of
//! the Server page, which keeps the server locked on an installed computer
//! until Unlock. The first setup is open to everyone; once the computer has
//! a server, joining another one needs administrator rights. A join to the
//! server the computer is already on, and a client that runs without
//! installing, need nothing more.
//!
//! Only std, so the tests run with `rustc --test` alone.

/// The host of a server address as the settings and invites write it
/// (`host`, `host:port`, `[v6]:port`, with or without a scheme), lower case
/// and without its port. The same as serverHostOf in the Flutter UI.
pub fn server_host(address: &str) -> String {
    let mut s = address.trim().to_lowercase();
    if let Some(at) = s.find("://") {
        s = s[at + 3..].to_owned();
    }
    if let Some(slash) = s.find('/') {
        s.truncate(slash);
    }
    if let Some(rest) = s.strip_prefix('[') {
        return match rest.find(']') {
            Some(end) => rest[..end].to_owned(),
            None => s,
        };
    }
    // One colon is a port; more is an IPv6 address without brackets
    if let (Some(first), Some(last)) = (s.find(':'), s.rfind(':')) {
        if first == last {
            s.truncate(first);
        }
    }
    s
}

/// Why this `--join` may not run, None when it may: on an installed
/// computer that has an ID server ([current_server]) a join to another
/// host ([join_host], the console the code goes to) needs administrator
/// rights ([admin]).
pub fn join_refusal(
    installed: bool,
    admin: bool,
    current_server: &str,
    join_host: Option<&str>,
) -> Option<String> {
    if !installed || admin || current_server.trim().is_empty() {
        return None;
    }
    let join_host = join_host?;
    if server_host(current_server) == server_host(join_host) {
        return None;
    }
    Some(format!(
        "This computer is on the server {}. Joining {} instead needs administrator rights: run the command again as administrator.",
        current_server.trim(),
        join_host.trim()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_of_an_address() {
        assert_eq!(server_host("http://10.10.10.74:5000/"), "10.10.10.74");
        assert_eq!(server_host(" Desk.Example.com:21116 "), "desk.example.com");
        assert_eq!(server_host("[::1]:3375"), "::1");
        assert_eq!(server_host("2001:db8::1"), "2001:db8::1");
    }

    #[test]
    fn another_server_on_an_installed_computer_needs_an_administrator() {
        let refusal = join_refusal(true, false, "10.0.0.5:21116", Some("desk.example.com:3375"));
        let text = refusal.expect("a join to another server is refused");
        assert!(text.contains("10.0.0.5:21116"), "{text}");
        assert!(text.contains("desk.example.com:3375"), "{text}");
        assert!(text.contains("administrator"), "{text}");
    }

    #[test]
    fn the_first_setup_stays_open() {
        assert_eq!(join_refusal(true, false, "", Some("desk.example.com")), None);
        assert_eq!(join_refusal(true, false, "  ", Some("desk.example.com")), None);
    }

    #[test]
    fn the_same_server_on_another_port_stays_open() {
        assert_eq!(join_refusal(true, false, "desk.example.com", Some("desk.example.com:3375")), None);
        assert_eq!(join_refusal(true, false, "[fd00::5]:21116", Some("[FD00::5]:3375")), None);
    }

    #[test]
    fn an_administrator_and_a_client_without_installing_may_join() {
        assert_eq!(join_refusal(true, true, "10.0.0.5", Some("desk.example.com")), None);
        assert_eq!(join_refusal(false, false, "10.0.0.5", Some("desk.example.com")), None);
    }

    #[test]
    fn a_code_without_a_console_is_left_to_the_join() {
        assert_eq!(join_refusal(true, false, "10.0.0.5", None), None);
    }
}
