//! The message window of the response action `response.message` on a
//! Linux desktop (neodeskapp/neodesk#977): the desktop's own dialog tool
//! shows it in the session of the person at the screen, zenity (GNOME and
//! most others) or else kdialog (KDE). Windows uses the system's message
//! box from the service (actions.rs).
//!
//! - The session is the one logind reports as an active graphical user
//!   session (class user, state active, type x11 or wayland, not remote),
//!   the seat0 one when there are several. A greeter, a text console or
//!   nobody signed in is no session for the window.
//! - The tool's environment is built from scratch from that session: no
//!   variable of the service and none read from the person's processes,
//!   which could name another display or bus.
//! - The tool is one executable file from the system's program folders,
//!   never found through PATH; the same file decides the capability and
//!   runs.
//! - The text is shown as it came: zenity gets `--no-markup`, kdialog the
//!   text with its HTML characters and backslashes written as entities.
//!   Title and text go as `--option=value`, so a title starting with "-"
//!   is never read as one of the tool's own options.
//!
//! This file uses nothing but std, so its tests also run on their own:
//! `rustc --edition 2021 --test src/response/desktop_message.rs`.

use std::path::{Path, PathBuf};

/// The folders the dialog tool is taken from, in this order.
pub const TOOL_DIRS: &[&str] = &["/usr/bin", "/bin", "/usr/local/bin"];

/// Where loginctl is taken from, the first that exists.
pub const LOGINCTL: &[&str] = &["/usr/bin/loginctl", "/bin/loginctl"];

/// The PATH the tool runs with.
pub const TOOL_PATH: &str = "/usr/bin:/bin";

/// A dialog tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Zenity,
    Kdialog,
}

impl Tool {
    pub fn program(self) -> &'static str {
        match self {
            Tool::Zenity => "zenity",
            Tool::Kdialog => "kdialog",
        }
    }
}

/// The tool to use and its file: zenity from the first folder of `dirs`
/// that has an executable one, else kdialog the same way, else none (the
/// device then lists no message capability). `executable` says whether a
/// path is an executable file.
pub fn find_tool(dirs: &[&Path], executable: impl Fn(&Path) -> bool) -> Option<(Tool, PathBuf)> {
    find_tools(dirs, executable).into_iter().next()
}

/// Every tool found, in the order they are tried: zenity's file, then
/// kdialog's, each from the first folder of `dirs` that has one. A tool
/// that can't start after all gives way to the next.
pub fn find_tools(dirs: &[&Path], executable: impl Fn(&Path) -> bool) -> Vec<(Tool, PathBuf)> {
    [Tool::Zenity, Tool::Kdialog]
        .into_iter()
        .filter_map(|tool| dirs.iter().map(|dir| dir.join(tool.program())).find(|p| executable(p)).map(|p| (tool, p)))
        .collect()
}

/// The arguments after the program that show `body` under `title` until
/// OK or `wait_seconds`.
pub fn args(tool: Tool, title: &str, body: &str, wait_seconds: u64) -> Vec<String> {
    match tool {
        Tool::Zenity => vec![
            "--info".to_owned(),
            "--no-markup".to_owned(),
            "--width=420".to_owned(),
            format!("--title={title}"),
            format!("--text={body}"),
            format!("--timeout={wait_seconds}"),
        ],
        // kdialog has no time limit: the caller ends it after wait_seconds
        Tool::Kdialog => vec![
            format!("--title={title}"),
            format!("--msgbox=<qt>{}</qt>", entities(body).replace('\n', "<br>")),
        ],
    }
}

/// `text` with `& < > " ' \` as HTML entities.
fn entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\\' => out.push_str("&#92;"),
            c => out.push(c),
        }
    }
    out
}

/// How a window ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Closed {
    Ok,
    TimedOut,
    Failed(String),
}

/// How the window ended, by the tool's exit code (None: it ended by a
/// signal) and whether the caller ended it at the time limit.
pub fn closed(tool: Tool, code: Option<i32>, ended_at_limit: bool) -> Closed {
    if ended_at_limit {
        return Closed::TimedOut;
    }
    match (tool, code) {
        (_, Some(0)) => Closed::Ok,
        (Tool::Zenity, Some(5)) => Closed::TimedOut,
        (_, Some(1)) => Closed::Failed("The window closed without OK.".to_owned()),
        (_, Some(code)) => Closed::Failed(format!("The window could not be shown ({} exited with {code}).", tool.program())),
        (_, None) => Closed::Failed(format!("{} was stopped.", tool.program())),
    }
}

/// A logind session as `loginctl show-session <id>` describes it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub uid: u32,
    pub user: String,
    pub class: String,
    pub state: String,
    pub kind: String,
    pub remote: bool,
    pub seat: String,
    /// The X11 display logind knows ("" for Wayland)
    pub display: String,
}

/// The session IDs of `loginctl list-sessions --no-legend`.
pub fn session_ids(list: &str) -> Vec<String> {
    list.lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map(str::to_owned)
        .collect()
}

/// The session `id` from the `key=value` lines of `loginctl show-session`.
pub fn parse_session(id: &str, text: &str) -> Session {
    let mut s = Session { id: id.to_owned(), ..Default::default() };
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        match key.trim() {
            "User" => s.uid = value.parse().unwrap_or(0),
            "Name" => s.user = value.to_owned(),
            "Class" => s.class = value.to_owned(),
            "State" => s.state = value.to_owned(),
            "Type" => s.kind = value.to_owned(),
            "Remote" => s.remote = value == "yes",
            "Seat" => s.seat = value.to_owned(),
            "Display" => s.display = value.to_owned(),
            _ => {}
        }
    }
    s
}

/// The session the window opens in: the active graphical session of a
/// signed-in person on this computer's screen; the seat0 one when there
/// are several, none when that doesn't decide. Root's session and a
/// greeter's never count.
pub fn choose_session(sessions: &[Session]) -> Option<&Session> {
    let fit: Vec<&Session> = sessions
        .iter()
        .filter(|s| {
            s.class == "user"
                && s.state == "active"
                && matches!(s.kind.as_str(), "x11" | "wayland")
                && !s.remote
                && s.uid != 0
                && !s.user.is_empty()
        })
        .collect();
    match fit.as_slice() {
        [one] => Some(one),
        _ => {
            let seat0: Vec<&Session> = fit.iter().copied().filter(|s| s.seat == "seat0").collect();
            if seat0.len() == 1 { Some(seat0[0]) } else { None }
        }
    }
}

/// Why no window opens in the chosen session.
#[derive(Debug, PartialEq, Eq)]
pub enum NoDisplay {
    /// Another graphical session of the same account shares the runtime
    /// folder, or it holds several live Wayland sockets: no telling which
    /// screen is the chosen session's.
    Ambiguous,
    /// The Wayland session has no live socket in its runtime folder.
    NoSocket,
}

/// The Wayland socket of `session` (None for an X11 session, which has
/// its display from logind): the one live `wayland-<n>` socket of the
/// account's runtime folder, and only while it can be the chosen
/// session's alone. `all` are the sessions logind described, `unresolved`
/// says whether logind failed to describe one it listed. `probe` lists the
/// folder's live sockets; it runs only for a Wayland session, and its
/// error (a socket that can't be told live or dead) refuses as well.
///
/// Ambiguous, so no window: another graphical session of the account,
/// also one that is closing (its compositor may still listen); a session
/// logind didn't describe (it may be one); several live sockets.
pub fn wayland_for(
    session: &Session,
    all: &[Session],
    unresolved: bool,
    probe: impl FnOnce() -> Result<Vec<String>, NoDisplay>,
) -> Result<Option<String>, NoDisplay> {
    if session.kind != "wayland" {
        return Ok(None);
    }
    let others = all
        .iter()
        .any(|s| s.id != session.id && s.uid == session.uid && matches!(s.kind.as_str(), "x11" | "wayland"));
    if others || unresolved {
        return Err(NoDisplay::Ambiguous);
    }
    let live = probe()?;
    let sockets: Vec<&String> = live.iter().filter(|n| is_wayland_name(n)).collect();
    match sockets.as_slice() {
        [one] => Ok(Some((*one).clone())),
        [] => Err(NoDisplay::NoSocket),
        _ => Err(NoDisplay::Ambiguous),
    }
}

/// `wayland-<n>`, not its lock file.
pub fn is_wayland_name(name: &str) -> bool {
    name.strip_prefix("wayland-").map_or(false, |n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The tool's whole environment for `session`: built from the session and
/// the person's account, nothing taken from the service or from other
/// processes. `home` is the person's home folder, `wayland` the socket
/// found in the runtime folder, `xauth` the X authority file found.
pub fn session_env(session: &Session, home: &str, wayland: Option<&str>, xauth: Option<&str>) -> Vec<(&'static str, String)> {
    let runtime = format!("/run/user/{}", session.uid);
    let mut env = vec![
        ("PATH", TOOL_PATH.to_owned()),
        ("HOME", home.to_owned()),
        ("USER", session.user.clone()),
        ("LOGNAME", session.user.clone()),
        ("XDG_RUNTIME_DIR", runtime.clone()),
        ("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={runtime}/bus")),
        ("XDG_SESSION_TYPE", session.kind.clone()),
    ];
    if session.kind == "wayland" {
        if let Some(socket) = wayland {
            env.push(("WAYLAND_DISPLAY", socket.to_owned()));
        }
    }
    if !session.display.is_empty() {
        env.push(("DISPLAY", session.display.clone()));
        if let Some(xauth) = xauth {
            env.push(("XAUTHORITY", xauth.to_owned()));
        }
    }
    env.retain(|(_, v)| !v.is_empty());
    env
}

/// Where the session's X authority file may be, in order: GDM's in the
/// runtime folder, then the home folder's.
pub fn xauth_candidates(uid: u32, home: &str) -> Vec<String> {
    let mut out = vec![format!("/run/user/{uid}/gdm/Xauthority")];
    if !home.is_empty() {
        out.push(format!("{}/.Xauthority", home.trim_end_matches('/')));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zenity_first_then_kdialog_from_the_system_folders_only() {
        let dirs = [Path::new("/usr/bin"), Path::new("/bin")];
        let has = |files: &'static [&'static str]| move |p: &Path| files.iter().any(|f| Path::new(f) == p);
        assert_eq!(find_tool(&dirs, has(&["/usr/bin/zenity", "/usr/bin/kdialog"])), Some((Tool::Zenity, "/usr/bin/zenity".into())));
        assert_eq!(find_tool(&dirs, has(&["/bin/zenity"])), Some((Tool::Zenity, "/bin/zenity".into())));
        // A zenity that isn't executable doesn't hide kdialog
        assert_eq!(find_tool(&dirs, has(&["/usr/bin/kdialog"])), Some((Tool::Kdialog, "/usr/bin/kdialog".into())));
        assert_eq!(find_tool(&dirs, has(&["/home/me/bin/zenity"])), None);
        assert_eq!(find_tool(&dirs, |_| false), None);
        assert_eq!(
            find_tools(&dirs, has(&["/bin/zenity", "/usr/bin/kdialog"])),
            vec![(Tool::Zenity, "/bin/zenity".into()), (Tool::Kdialog, "/usr/bin/kdialog".into())]
        );
    }

    /// The text is never markup: a link or a tag in it shows as typed; a
    /// title starting with "-" stays the title.
    #[test]
    fn the_text_shows_as_it_came() {
        let body = "From your IT\n\nSee <b>this</b> & <a href='x'>that</a> in C:\\new";
        let z = args(Tool::Zenity, "-platform", body, 60);
        assert!(z.contains(&"--no-markup".to_owned()));
        assert!(z.contains(&format!("--text={body}")));
        assert!(z.contains(&"--timeout=60".to_owned()));
        assert!(z.contains(&"--title=-platform".to_owned()));
        let k = args(Tool::Kdialog, "-platform", body, 60);
        assert_eq!(
            k,
            vec![
                "--title=-platform".to_owned(),
                "--msgbox=<qt>From your IT<br><br>See &lt;b&gt;this&lt;/b&gt; &amp; &lt;a href=&#39;x&#39;&gt;that&lt;/a&gt; in C:&#92;new</qt>".to_owned()
            ]
        );
        for a in z.iter().chain(k.iter()) {
            assert!(a.starts_with("--"), "{a}");
        }
    }

    #[test]
    fn the_end_of_the_window_reads_as_ok_time_or_failure() {
        assert_eq!(closed(Tool::Zenity, Some(0), false), Closed::Ok);
        assert_eq!(closed(Tool::Zenity, Some(5), false), Closed::TimedOut);
        assert_eq!(closed(Tool::Kdialog, Some(5), false), Closed::Failed("The window could not be shown (kdialog exited with 5).".to_owned()));
        assert_eq!(closed(Tool::Kdialog, None, true), Closed::TimedOut);
        assert!(matches!(closed(Tool::Zenity, Some(1), false), Closed::Failed(_)));
        assert!(matches!(closed(Tool::Zenity, None, false), Closed::Failed(_)));
    }

    fn sample(id: &str, text: &str) -> Session {
        parse_session(id, text)
    }

    /// From logind's own answers: a greeter, a text console, two sessions
    /// of one person, nobody signed in.
    #[test]
    fn the_window_goes_to_the_active_graphical_session_of_a_person() {
        let list = "     2   1000 anna seat0 tty2\n    c1    127 sddm seat0 tty1\n     5   1000 anna      pts/0\n\n";
        assert_eq!(session_ids(list), vec!["2", "c1", "5"]);
        let greeter = sample("c1", "Id=c1\nUser=127\nName=sddm\nSeat=seat0\nType=x11\nClass=greeter\nState=active\nRemote=no\nDisplay=:0\n");
        let anna_x11 = sample("2", "Id=2\nUser=1000\nName=anna\nSeat=seat0\nType=x11\nClass=user\nState=active\nRemote=no\nDisplay=:1\n");
        let anna_ssh = sample("5", "Id=5\nUser=1000\nName=anna\nType=tty\nClass=user\nState=active\nRemote=yes\nRemoteHost=10.0.0.5\n");
        let anna_away = sample("3", "Id=3\nUser=1000\nName=anna\nSeat=seat0\nType=wayland\nClass=user\nState=online\nRemote=no\n");
        assert_eq!(anna_x11.uid, 1000);
        assert_eq!(anna_x11.display, ":1");
        // Only the greeter: nobody is signed in
        assert_eq!(choose_session(&[greeter.clone()]), None);
        assert_eq!(choose_session(&[]), None);
        // The person's active desktop, not the greeter, the ssh login or the
        // session that isn't in front
        let all = [greeter.clone(), anna_ssh.clone(), anna_away.clone(), anna_x11.clone()];
        assert_eq!(choose_session(&all).map(|s| s.id.as_str()), Some("2"));
        // Two active graphical sessions: the seat0 one
        let mut other_seat = anna_x11.clone();
        other_seat.id = "7".into();
        other_seat.seat = "seat1".into();
        other_seat.display = ":2".into();
        assert_eq!(choose_session(&[other_seat.clone(), anna_x11.clone()]).map(|s| s.id.as_str()), Some("2"));
        let mut no_seat0 = anna_x11.clone();
        no_seat0.seat = "seat2".into();
        assert_eq!(choose_session(&[other_seat, no_seat0]), None, "two sessions and no seat0 decides nothing");
        // Root's session doesn't count
        let mut root = anna_x11.clone();
        root.uid = 0;
        root.user = "root".into();
        assert_eq!(choose_session(&[root]), None);
    }

    #[test]
    fn the_environment_comes_from_the_session_only() {
        let x11 = sample("2", "User=1000\nName=anna\nType=x11\nClass=user\nState=active\nDisplay=:1\n");
        assert_eq!(
            session_env(&x11, "/home/anna", Some("wayland-0"), Some("/run/user/1000/gdm/Xauthority")),
            vec![
                ("PATH", TOOL_PATH.to_owned()),
                ("HOME", "/home/anna".to_owned()),
                ("USER", "anna".to_owned()),
                ("LOGNAME", "anna".to_owned()),
                ("XDG_RUNTIME_DIR", "/run/user/1000".to_owned()),
                ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus".to_owned()),
                ("XDG_SESSION_TYPE", "x11".to_owned()),
                ("DISPLAY", ":1".to_owned()),
                ("XAUTHORITY", "/run/user/1000/gdm/Xauthority".to_owned()),
            ]
        );
        let wayland = sample("3", "User=1000\nName=anna\nType=wayland\nClass=user\nState=active\n");
        let env = session_env(&wayland, "/home/anna", Some("wayland-0"), None);
        assert!(env.contains(&("WAYLAND_DISPLAY", "wayland-0".to_owned())));
        assert!(!env.iter().any(|(k, _)| *k == "DISPLAY" || *k == "XAUTHORITY"));
        assert!(is_wayland_name("wayland-0") && is_wayland_name("wayland-12"));
        assert!(!is_wayland_name("wayland-0.lock") && !is_wayland_name("wayland-") && !is_wayland_name("bus"));
        assert_eq!(xauth_candidates(1000, "/home/anna/"), vec!["/run/user/1000/gdm/Xauthority", "/home/anna/.Xauthority"]);
    }

    /// The Wayland socket is the chosen session's or none: two graphical
    /// sessions of one account (two seats) share the runtime folder, so
    /// the window opens in neither; a stale file or a dead socket left
    /// beside the live one doesn't count (#977).
    #[test]
    fn the_wayland_socket_is_the_sessions_or_none() {
        let seat0 = sample("2", "User=1000\nName=anna\nSeat=seat0\nType=wayland\nClass=user\nState=active\n");
        let seat1 = sample("7", "User=1000\nName=anna\nSeat=seat1\nType=wayland\nClass=user\nState=active\n");
        let x11 = sample("4", "User=1000\nName=anna\nSeat=seat0\nType=x11\nClass=user\nState=active\nDisplay=:1\n");
        let live = |names: &[&str]| {
            let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            move || -> Result<Vec<String>, NoDisplay> { Ok(names) }
        };
        let one = [seat0.clone()];
        // One session, one live socket: it (the caller's probe left out a
        // stale file and a dead socket)
        assert_eq!(wayland_for(&seat0, &one, false, live(&["wayland-1"])), Ok(Some("wayland-1".to_owned())));
        assert_eq!(wayland_for(&seat0, &one, false, live(&["wayland-1", "wayland-1.lock"])), Ok(Some("wayland-1".to_owned())));
        // Two seats of one account: the seat0 session is chosen, but its
        // socket can't be told from the other's
        let two = [seat0.clone(), seat1.clone()];
        assert_eq!(choose_session(&two).map(|s| s.id.as_str()), Some("2"));
        assert_eq!(wayland_for(&seat0, &two, false, live(&["wayland-0", "wayland-1"])), Err(NoDisplay::Ambiguous));
        assert_eq!(wayland_for(&seat0, &two, false, live(&["wayland-0"])), Err(NoDisplay::Ambiguous));
        // A closing session of the account still counts: its compositor
        // may still listen
        let mut closing = seat1.clone();
        closing.state = "closing".into();
        assert_eq!(wayland_for(&seat0, &[seat0.clone(), closing], false, live(&["wayland-0"])), Err(NoDisplay::Ambiguous));
        // A session logind listed but didn't describe may be one too
        assert_eq!(wayland_for(&seat0, &one, true, live(&["wayland-0"])), Err(NoDisplay::Ambiguous));
        // Two live sockets in one session's folder: no guess either
        assert_eq!(wayland_for(&seat0, &one, false, live(&["wayland-0", "wayland-1"])), Err(NoDisplay::Ambiguous));
        assert_eq!(wayland_for(&seat0, &one, false, live(&[])), Err(NoDisplay::NoSocket));
        // A socket the probe couldn't tell (a full queue) refuses
        assert_eq!(wayland_for(&seat0, &one, false, || Err(NoDisplay::Ambiguous)), Err(NoDisplay::Ambiguous));
        // An X11 session has its display from logind: no probe at all,
        // whatever else there is
        assert_eq!(wayland_for(&x11, &[x11.clone(), seat1.clone()], true, || -> Result<Vec<String>, NoDisplay> { panic!("probed") }), Ok(None));
        // Another person's session doesn't make it ambiguous
        let mut ben = seat1.clone();
        ben.uid = 1001;
        ben.user = "ben".into();
        assert_eq!(wayland_for(&seat0, &[seat0.clone(), ben], false, live(&["wayland-0"])), Ok(Some("wayland-0".to_owned())));
    }
}
