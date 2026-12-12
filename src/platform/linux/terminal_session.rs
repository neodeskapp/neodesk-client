//! When a `--server` on Linux may open a terminal.
//!
//! A terminal runs as the server's own account. A server the service
//! started for a login screen (as root or as the greeter's account, Wayland
//! or X11) opens none: nobody is signed in there. The service marks it with
//! an empty [`LOGIND_SESSION_ARG`]. A root server opens one only while the
//! root desktop it was started for is the active local session of its seat:
//! the service names that logind session with [`LOGIND_SESSION_ARG`], and
//! `loginctl show-session` tells whether it is still an active local root
//! desktop. A server of an ordinary account opens that account's terminal.
//!
//! Std only, so the tests run alone:
//! `rustc --edition 2021 --test src/platform/linux/terminal_session.rs`.

/// The argument after `--server` that names the logind session the server
/// was started for. Empty marks a login screen.
pub(crate) const LOGIND_SESSION_ARG: &str = "--logind-session=";

/// The properties [`root_desktop_display`] reads from `loginctl show-session`.
pub(crate) const SESSION_PROPERTIES: [&str; 8] = [
    "Id", "User", "Class", "State", "Remote", "Seat", "Type", "Display",
];

/// What a server decides about a terminal before asking logind.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TerminalRule<'a> {
    Allow,
    Refuse,
    /// A root server: allowed only while this logind session (empty: the
    /// caller's own) is an active local root desktop.
    CheckRootDesktop(&'a str),
}

/// `arg`: the server's argument after `--server`; `euid`: its account.
/// The login-screen mark decides before the account does.
pub(crate) fn terminal_rule(arg: Option<&str>, euid: u32) -> TerminalRule<'_> {
    if arg == Some(LOGIND_SESSION_ARG) {
        return TerminalRule::Refuse;
    }
    if euid != 0 {
        return TerminalRule::Allow;
    }
    match logind_selector(arg) {
        Some(id) => TerminalRule::CheckRootDesktop(id),
        None => TerminalRule::Refuse,
    }
}

/// The logind session a root server checks, from its argument after
/// `--server`: `None` for a login screen, which gets no root terminal, and
/// `Some("")` (the caller's own session) for a root server started by hand.
pub(crate) fn logind_selector(arg: Option<&str>) -> Option<&str> {
    match arg.and_then(|arg| arg.strip_prefix(LOGIND_SESSION_ARG)) {
        Some("") => None,
        None => Some(""),
        Some(id) => Some(id),
    }
}

/// What is left to check about an X11 display once logind's answer passed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DisplayCheck<'a> {
    /// The server's display is the session's.
    Matched,
    /// logind names no display (GDM on Xorg): the session of the root X
    /// server on the local socket of `number` has to be `session`.
    SocketSession { number: u32, session: &'a str },
}

/// Whether `properties` (`loginctl show-session` output, one `Key=value` per
/// line) describe the active local graphical root session `id`, shown on
/// `display` (the server's `DISPLAY`). `hostname` is this computer's name,
/// which an X11 display may carry for a local server.
pub(crate) fn root_desktop_display<'a>(
    properties: &'a str,
    id: &str,
    display: Option<&str>,
    hostname: Option<&str>,
) -> Option<DisplayCheck<'a>> {
    let value = |key: &str| {
        let mut fields = properties
            .lines()
            .filter_map(|line| line.strip_prefix(key)?.strip_prefix('='));
        let first = fields.next()?;
        fields.next().is_none().then_some(first)
    };
    if (!id.is_empty() && value("Id")? != id)
        || value("User")? != "0"
        // A session that logs out stays the seat's active one for a while,
        // with State=closing
        || value("State")? != "active"
        || value("Remote")? != "no"
        || value("Seat")?.is_empty()
        || !matches!(
            value("Class")?,
            "user" | "user-early" | "user-light" | "user-early-light"
        )
    {
        return None;
    }
    match value("Type")? {
        "wayland" => Some(DisplayCheck::Matched),
        "x11" => {
            let server = x11_server(display?, hostname)?;
            match value("Display")? {
                "" if server.0.is_empty() && server.1.bytes().all(|b| b.is_ascii_digit()) => {
                    Some(DisplayCheck::SocketSession {
                        number: server.1.parse().ok()?,
                        session: value("Id").filter(|id| !id.is_empty())?,
                    })
                }
                expected if x11_server(expected, hostname) == Some(server) => {
                    Some(DisplayCheck::Matched)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// The host (empty when local) and display number of an X11 display name.
fn x11_server<'a>(display: &'a str, hostname: Option<&str>) -> Option<(&'a str, &'a str)> {
    let (host, number) = display.rsplit_once(':')?;
    let number = number.split('.').next()?;
    let local = matches!(host, "" | "unix" | "unix/") || hostname == Some(host);
    (!number.is_empty()).then_some((if local { "" } else { host }, number))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: Option<&str> = Some("desk");

    fn matched(props: &str, id: &str, display: Option<&str>) -> bool {
        match root_desktop_display(props, id, display, HOST) {
            Some(DisplayCheck::Matched) => true,
            None => false,
            Some(other) => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn login_screens_are_marked_and_hand_started_servers_check_their_own_session() {
        assert_eq!(logind_selector(Some(LOGIND_SESSION_ARG)), None);
        assert_eq!(logind_selector(None), Some(""));
        assert_eq!(logind_selector(Some("--logind-session=7")), Some("7"));
        assert_eq!(logind_selector(Some("--other")), Some(""));
    }

    #[test]
    fn a_login_screen_server_opens_no_terminal_whatever_its_account() {
        for euid in [0, 120, 1000] {
            assert_eq!(terminal_rule(Some(LOGIND_SESSION_ARG), euid), TerminalRule::Refuse, "{euid}");
        }
        assert_eq!(terminal_rule(None, 1000), TerminalRule::Allow);
        assert_eq!(terminal_rule(Some("--other"), 1000), TerminalRule::Allow);
        assert_eq!(terminal_rule(None, 0), TerminalRule::CheckRootDesktop(""));
        assert_eq!(
            terminal_rule(Some("--logind-session=7"), 0),
            TerminalRule::CheckRootDesktop("7")
        );
    }

    #[test]
    fn root_terminal_requires_its_own_active_local_desktop() {
        let session = "Id=7\nUser=0\nClass=user\nSeat=seat0\nState=active\nRemote=no";
        let x11 = format!("{session}\nType=x11\nDisplay=desk:0");
        assert!(matched(&x11, "7", Some(":0.0")));
        assert!(matched(&x11, "7", Some("unix/:0.0")));
        assert!(!matched(&x11, "7", Some("tcp/:0")));
        assert!(!matched(&x11, "8", Some(":0")));
        assert!(!matched(&x11, "7", Some(":1")));
        assert!(!matched(&x11, "7", None));
        assert!(!matched(&x11, "7", Some("other.desk:0")));

        let wayland = format!("{session}\nType=wayland");
        assert!(matched(&wayland, "7", None));
        assert!(matched(&wayland, "", None));
        // A login screen, another account, a remote session, a logout
        assert!(!matched(&wayland.replace("Class=user", "Class=greeter"), "7", None));
        assert!(!matched(&wayland.replace("User=0", "User=1000"), "7", None));
        assert!(!matched(&wayland.replace("Remote=no", "Remote=yes"), "7", None));
        assert!(!matched(&wayland.replace("Seat=seat0", "Seat="), "7", None));
        assert!(!matched(&wayland.replace("State=active", "State=closing"), "7", None));
        assert!(!matched(&wayland.replace("State=active", "State=online"), "7", None));
        assert!(!matched(&format!("{session}\nType=tty"), "7", None));
        for required in session.lines() {
            let missing = wayland.replace(required, "");
            assert!(!matched(&missing, "7", None), "{required}");
        }
        // A property given twice is not trusted
        assert!(!matched(&format!("{wayland}\nUser=0"), "7", None));
        // UserX= is not User=
        assert!(!matched(&wayland.replace("User=0", "UserX=0"), "7", None));
    }

    #[test]
    fn gdm_x11_without_a_display_checks_the_x_servers_session() {
        let session =
            "Id=8\nUser=0\nClass=user\nSeat=seat0\nState=active\nRemote=no\nType=x11\nDisplay=";
        assert_eq!(
            root_desktop_display(session, "8", Some(":1"), HOST),
            Some(DisplayCheck::SocketSession { number: 1, session: "8" })
        );
        assert_eq!(
            root_desktop_display(session, "8", Some("unix/:1"), HOST),
            Some(DisplayCheck::SocketSession { number: 1, session: "8" })
        );
        assert_eq!(root_desktop_display(session, "8", Some("remote:1"), HOST), None);
        assert_eq!(root_desktop_display(session, "8", Some(":1a"), HOST), None);
    }
}
