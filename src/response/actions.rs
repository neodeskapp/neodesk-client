//! The one-shot actions on the computer: end the incoming sessions, lock
//! the screen, show the message window. Each runs on a thread of its own;
//! mod.rs checks the command first.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::wire::{code, MessageArgs, Outcome};

/// How long the device waits for the sessions it ended to close.
const END_WAIT: Duration = Duration::from_secs(8);

/// The kind of an incoming session as section 3.1 names it.
fn kind_name(kind: &crate::server::AuthConnType) -> &'static str {
    use crate::server::AuthConnType::*;
    match kind {
        Remote => "remote",
        FileTransfer => "file",
        PortForward => "port_forward",
        ViewCamera => "camera",
        Terminal => {
            if crate::headless::ENABLED {
                "shell"
            } else {
                "terminal"
            }
        }
    }
}

/// Ends every incoming session, as the console's disconnect list does,
/// and waits until they are closed.
pub fn end_sessions() -> Outcome {
    end_sessions_with(&LiveSessions, END_WAIT, Duration::from_millis(200))
}

/// The incoming sessions end_sessions works on: the server's own, or a
/// test's.
pub(crate) trait Sessions {
    /// The IDs of the sessions that are open now.
    fn alive(&self) -> Vec<i32>;
    /// The kinds of the sessions `ids`, as section 3.1 names them.
    fn kinds(&self, ids: &[i32]) -> Vec<&'static str>;
    /// Tells the sessions `ids` to close.
    fn disconnect(&self, ids: Vec<i32>);
}

struct LiveSessions;

impl Sessions for LiveSessions {
    fn alive(&self) -> Vec<i32> {
        crate::server::Connection::alive_conns()
    }
    fn kinds(&self, ids: &[i32]) -> Vec<&'static str> {
        crate::server::AUTHED_CONNS
            .lock()
            .map(|conns| {
                conns
                    .iter()
                    .filter(|c| ids.contains(&c.conn_id))
                    .map(|c| kind_name(&c.conn_type))
                    .collect()
            })
            .unwrap_or_default()
    }
    fn disconnect(&self, ids: Vec<i32>) {
        crate::hbbs_http::sync::disconnect(ids);
    }
}

/// End sessions on `sessions`: every open one is told to close, and the
/// result says how many closed within `wait` and of which kinds.
pub(crate) fn end_sessions_with(sessions: &dyn Sessions, wait: Duration, step: Duration) -> Outcome {
    let ids = sessions.alive();
    let mut kinds = sessions.kinds(&ids);
    kinds.sort();
    kinds.dedup();
    if ids.is_empty() {
        return Outcome::done(json!({"ended": 0, "kinds": []}));
    }
    sessions.disconnect(ids.clone());
    let start = Instant::now();
    loop {
        let alive = sessions.alive();
        let left = ids.iter().filter(|id| alive.contains(id)).count();
        if left == 0 {
            return Outcome::done(json!({"ended": ids.len(), "kinds": kinds}));
        }
        if start.elapsed() >= wait {
            return Outcome::failed(
                code::FAILED,
                &format!("{left} of {} sessions were still open after {} seconds.", ids.len(), wait.as_secs()),
            );
        }
        std::thread::sleep(step);
    }
}

/// Whether this build and its rights lock the screen: the Windows service
/// (LocalSystem in the signed-in person's session) and root on Linux.
pub fn can_lock() -> bool {
    cfg!(any(windows, target_os = "linux")) && crate::fleet::host_is_elevated()
}

/// Locks the signed-in person's session.
pub fn lock_screen() -> Outcome {
    if !can_lock() {
        return Outcome::refused(if cfg!(any(windows, target_os = "linux")) {
            code::NOT_ELEVATED
        } else {
            code::UNSUPPORTED_OS
        });
    }
    lock_platform()
}

/// The result of a lock over `total` signed-in sessions of which
/// `locked` are locked afterwards (wire format 3.2: every signed-in user's
/// session).
pub fn lock_result(total: usize, locked: usize) -> Outcome {
    if total == 0 {
        Outcome::refused(code::NO_USER_SESSION)
    } else if locked >= total {
        Outcome::done(json!({"locked": locked}))
    } else {
        Outcome::failed(code::FAILED, &format!("{locked} of {total} sessions locked."))
    }
}

/// The Windows sessions someone is signed in to: active or disconnected,
/// with a user name.
#[cfg(windows)]
fn signed_in_sessions() -> Vec<u32> {
    #[repr(C)]
    struct SessionInfo {
        session_id: u32,
        win_station_name: *mut u16,
        state: i32,
    }
    #[link(name = "wtsapi32")]
    extern "system" {
        fn WTSEnumerateSessionsW(
            server: *mut std::ffi::c_void,
            reserved: u32,
            version: u32,
            info: *mut *mut SessionInfo,
            count: *mut u32,
        ) -> i32;
        fn WTSQuerySessionInformationW(
            server: *mut std::ffi::c_void,
            session_id: u32,
            class: i32,
            buffer: *mut *mut u16,
            bytes: *mut u32,
        ) -> i32;
        fn WTSFreeMemory(memory: *mut std::ffi::c_void);
    }
    const WTS_ACTIVE: i32 = 0;
    const WTS_DISCONNECTED: i32 = 4;
    const WTS_USER_NAME: i32 = 5;
    let mut out = Vec::new();
    unsafe {
        let mut info: *mut SessionInfo = std::ptr::null_mut();
        let mut count = 0u32;
        if WTSEnumerateSessionsW(std::ptr::null_mut(), 0, 1, &mut info, &mut count) == 0 || info.is_null() {
            return out;
        }
        for i in 0..count as usize {
            let session = &*info.add(i);
            if session.session_id == 0 || !matches!(session.state, WTS_ACTIVE | WTS_DISCONNECTED) {
                continue;
            }
            let mut name: *mut u16 = std::ptr::null_mut();
            let mut bytes = 0u32;
            if WTSQuerySessionInformationW(std::ptr::null_mut(), session.session_id, WTS_USER_NAME, &mut name, &mut bytes) != 0
                && !name.is_null()
            {
                let named = *name != 0;
                WTSFreeMemory(name as *mut _);
                if named {
                    out.push(session.session_id);
                }
            }
        }
        WTSFreeMemory(info as *mut _);
    }
    out
}

#[cfg(windows)]
fn lock_platform() -> Outcome {
    use crate::platform::windows as win;
    let sessions = signed_in_sessions();
    for &session in &sessions {
        if !win::session_locked(session) && !win::lock_session(session) {
            hbb_common::log::warn!("response: the lock could not be started in session {session}");
        }
    }
    let start = Instant::now();
    loop {
        let locked = sessions.iter().filter(|s| win::session_locked(**s)).count();
        if locked == sessions.len() || start.elapsed() >= Duration::from_secs(8) {
            return lock_result(sessions.len(), locked);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The graphical sessions logind knows, as `loginctl list-sessions` and
/// `show-session` name them: their ids.
#[cfg(target_os = "linux")]
pub fn graphical_sessions(list: &str, kind_of: impl Fn(&str) -> String) -> Vec<String> {
    list.lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric()))
        .filter(|id| matches!(kind_of(id).trim(), "x11" | "wayland" | "mir"))
        .map(str::to_owned)
        .collect()
}

#[cfg(target_os = "linux")]
fn lock_platform() -> Outcome {
    let loginctl = |args: &[&str]| -> Option<String> {
        let out = std::process::Command::new("loginctl").args(args).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let Some(list) = loginctl(&["list-sessions", "--no-legend"]) else {
        return Outcome::failed(code::FAILED, "loginctl is not available.");
    };
    let sessions = graphical_sessions(&list, |id| {
        loginctl(&["show-session", id, "-p", "Type", "--value"]).unwrap_or_default()
    });
    if sessions.is_empty() {
        return lock_result(0, 0);
    }
    for id in &sessions {
        loginctl(&["lock-session", id]);
    }
    // Done only for sessions logind says are locked: a desktop without a
    // locker ignores the request
    let locked_now = || {
        sessions
            .iter()
            .filter(|id| {
                loginctl(&["show-session", id, "-p", "LockedHint", "--value"]).map_or(false, |v| v.trim() == "yes")
            })
            .count()
    };
    let start = Instant::now();
    loop {
        let locked = locked_now();
        if locked == sessions.len() || start.elapsed() >= Duration::from_secs(5) {
            return lock_result(sessions.len(), locked);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn lock_platform() -> Outcome {
    Outcome::refused(code::UNSUPPORTED_OS)
}

/// Whether this build shows the message window: the Windows service,
/// which shows it in the signed-in person's session, and a Linux desktop
/// with zenity or kdialog (desktop_message.rs). Not NeoDesk Headless,
/// which has nobody at the screen.
pub fn can_message() -> bool {
    #[cfg(windows)]
    return crate::fleet::host_is_elevated();
    #[cfg(target_os = "linux")]
    return !crate::headless::ENABLED && !linux_message_tools().is_empty();
    #[allow(unreachable_code)]
    false
}

/// The dialog tools of this Linux desktop, in the order they are tried:
/// executable files from the system's program folders, never found
/// through PATH.
#[cfg(target_os = "linux")]
fn linux_message_tools() -> Vec<(super::desktop_message::Tool, std::path::PathBuf)> {
    let dirs: Vec<&std::path::Path> = super::desktop_message::TOOL_DIRS.iter().map(std::path::Path::new).collect();
    super::desktop_message::find_tools(&dirs, is_executable)
}

/// Whether `path` is a file anyone may run (the window runs as the
/// signed-in person, not as the service's account).
#[cfg(target_os = "linux")]
fn is_executable(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).map_or(false, |m| m.is_file() && m.permissions().mode() & 0o001 != 0)
}

/// Runs `cmd` with its output read, until `deadline`: a program still
/// running then is ended and reaped, and a reader still waiting then (a
/// program that left a descendant holding its output) is given up; None
/// comes back in both cases.
#[cfg(target_os = "linux")]
fn output_until(mut cmd: std::process::Command, deadline: Instant) -> Option<std::process::Output> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.read_to_end(&mut out);
        let _ = tx.send(out);
    });
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let stdout = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()?;
    Some(std::process::Output { status, stdout, stderr: Vec::new() })
}

/// The text above the message: who sent it.
pub fn sender_line(it_name: &str) -> String {
    if it_name.is_empty() {
        crate::lang::translate("nd-response-from-it".to_owned())
    } else {
        crate::lang::translate_with("nd-response-from-it-name", &[it_name])
    }
}

/// What the window shows in its body: the sender line, then the text as
/// it came, plain.
pub fn message_body(it_name: &str, text: &str) -> String {
    format!("{}\n\n{}", sender_line(it_name), text)
}

/// The result of a window: the person pressed OK, or the time ran out.
pub enum Pressed {
    Ok,
    TimedOut,
    NoUser,
    Failed(String),
}

/// Shows the window and waits for the press or for `wait_seconds`.
/// `shown` runs once the window is on the screen.
pub fn show_message(args: &MessageArgs, it_name: &str, shown: impl FnOnce()) -> Pressed {
    show_platform(args, it_name, shown)
}

#[cfg(windows)]
fn show_platform(args: &MessageArgs, it_name: &str, shown: impl FnOnce()) -> Pressed {
    #[link(name = "wtsapi32")]
    extern "system" {
        fn WTSSendMessageW(
            server: *mut std::ffi::c_void,
            session_id: u32,
            title: *const u16,
            title_len: u32,
            message: *const u16,
            message_len: u32,
            style: u32,
            timeout: u32,
            response: *mut u32,
            wait: i32,
        ) -> i32;
    }
    const MB_OK: u32 = 0x0;
    const MB_ICONINFORMATION: u32 = 0x40;
    const MB_SYSTEMMODAL: u32 = 0x1000;
    const MB_SETFOREGROUND: u32 = 0x10000;
    const MB_TOPMOST: u32 = 0x40000;
    const IDOK: u32 = 1;
    const IDTIMEOUT: u32 = 32000;
    if crate::platform::get_active_username().is_empty() {
        return Pressed::NoUser;
    }
    let session = crate::platform::windows::get_current_session_id(true);
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
    // Windows draws the box's text as it is: no markup, no links
    let title = wide(&args.title);
    let body = wide(&message_body(it_name, &args.text.replace('\n', "\r\n")));
    shown();
    let mut response = 0u32;
    let ok = unsafe {
        WTSSendMessageW(
            std::ptr::null_mut(),
            session,
            title.as_ptr(),
            (title.len() * 2) as u32,
            body.as_ptr(),
            (body.len() * 2) as u32,
            MB_OK | MB_ICONINFORMATION | MB_SYSTEMMODAL | MB_SETFOREGROUND | MB_TOPMOST,
            args.wait_seconds as u32,
            &mut response,
            1,
        )
    };
    if ok == 0 {
        return Pressed::Failed(format!(
            "The window could not be shown (error {}).",
            std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
        ));
    }
    match response {
        IDOK => Pressed::Ok,
        IDTIMEOUT => Pressed::TimedOut,
        other => Pressed::Failed(format!("The window closed without OK ({other}).")),
    }
}

/// How long the whole session lookup may take: a stalled loginctl must not
/// hold the message worker.
#[cfg(target_os = "linux")]
const DISCOVERY_DEADLINE: Duration = Duration::from_secs(5);

/// What logind says: the session the window opens in, every session it
/// described, and whether it failed to describe one it listed.
#[cfg(target_os = "linux")]
struct Discovered {
    chosen: super::desktop_message::Session,
    all: Vec<super::desktop_message::Session>,
    unresolved: bool,
}

/// The sessions logind knows (loginctl from its system path, with an
/// empty environment, no pager and one deadline for all its calls).
#[cfg(target_os = "linux")]
fn logind_sessions() -> Option<Discovered> {
    let loginctl = super::desktop_message::LOGINCTL.iter().find(|p| std::path::Path::new(p).is_file())?;
    discover_sessions(std::path::Path::new(loginctl), Instant::now() + DISCOVERY_DEADLINE)
}

#[cfg(target_os = "linux")]
fn discover_sessions(loginctl: &std::path::Path, deadline: Instant) -> Option<Discovered> {
    use super::desktop_message as dm;
    let run = |args: &[&str]| -> Option<String> {
        if Instant::now() >= deadline {
            return None;
        }
        let mut cmd = std::process::Command::new(loginctl);
        cmd.arg("--no-pager").args(args).env_clear();
        let out = output_until(cmd, deadline)?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let ids = dm::session_ids(&run(&["list-sessions", "--no-legend"])?);
    let mut all = Vec::new();
    let mut unresolved = false;
    for id in &ids {
        match run(&["show-session", id]) {
            Some(text) => all.push(dm::parse_session(id, &text)),
            None if Instant::now() >= deadline => return None,
            None => unresolved = true,
        }
    }
    let chosen = dm::choose_session(&all)?.clone();
    Some(Discovered { chosen, all, unresolved })
}

/// The person's runtime folder, when it is a real folder of that account
/// (no symlink, owned by `uid`).
#[cfg(target_os = "linux")]
fn runtime_dir(uid: u32) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let dir = std::path::PathBuf::from(format!("/run/user/{uid}"));
    let meta = std::fs::symlink_metadata(&dir).ok()?;
    (meta.file_type().is_dir() && meta.uid() == uid).then_some(dir)
}

/// What a connect to a socket says without waiting: it answers, nobody
/// listens, or it can't tell (its queue is full).
#[cfg(target_os = "linux")]
#[derive(Debug, PartialEq, Eq)]
enum Probe {
    Live,
    Dead,
    Unknown,
}

/// Connects to the Unix socket `path` without blocking and closes again.
#[cfg(target_os = "linux")]
fn probe_socket(path: &std::path::Path) -> Probe {
    use nix::libc;
    use std::os::unix::ffi::OsStrExt;
    let bytes = path.as_os_str().as_bytes();
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if bytes.len() >= addr.sun_path.len() {
        return Probe::Unknown;
    }
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (dst, src) in addr.sun_path.iter_mut().zip(bytes) {
        *dst = *src as libc::c_char;
    }
    unsafe {
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Probe::Unknown;
        }
        let len = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
        let rc = libc::connect(fd, &addr as *const libc::sockaddr_un as *const libc::sockaddr, len);
        let err = if rc == 0 { 0 } else { *libc::__errno_location() };
        libc::close(fd);
        match err {
            0 => Probe::Live,
            libc::ECONNREFUSED | libc::ENOENT => Probe::Dead,
            _ => Probe::Unknown,
        }
    }
}

/// The `wayland-<n>` sockets in `dir` that are sockets and answer; Err when
/// one can't be told live or dead.
#[cfg(target_os = "linux")]
fn live_wayland_sockets(dir: &std::path::Path) -> Result<Vec<String>, super::desktop_message::NoDisplay> {
    use std::os::unix::fs::FileTypeExt;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(Vec::new());
    };
    let mut live = Vec::new();
    for e in entries.filter_map(|e| e.ok()) {
        let name = e.file_name().to_string_lossy().into_owned();
        let is_socket = std::fs::symlink_metadata(e.path()).map_or(false, |m| m.file_type().is_socket());
        if !super::desktop_message::is_wayland_name(&name) || !is_socket {
            continue;
        }
        match probe_socket(&e.path()) {
            Probe::Live => live.push(name),
            Probe::Dead => {}
            Probe::Unknown => return Err(super::desktop_message::NoDisplay::Ambiguous),
        }
    }
    live.sort();
    Ok(live)
}

/// Shows the window with zenity or kdialog in the session of the person
/// signed in at the screen: as that person, with an environment built
/// from that session alone, also when the server process runs as root.
#[cfg(target_os = "linux")]
fn show_platform(args: &MessageArgs, it_name: &str, shown: impl FnOnce()) -> Pressed {
    use super::desktop_message as dm;
    let tools = linux_message_tools();
    if tools.is_empty() {
        return Pressed::Failed("Neither zenity nor kdialog is installed.".to_owned());
    }
    let Some(Discovered { chosen: session, all: sessions, unresolved }) = logind_sessions() else {
        return Pressed::NoUser;
    };
    let account = match nix::unistd::User::from_uid(nix::unistd::Uid::from_raw(session.uid)) {
        Ok(Some(user)) => user,
        _ => return Pressed::Failed(format!("The account of {} was not found.", session.user)),
    };
    let home = account.dir.to_string_lossy().into_owned();
    let Some(runtime) = runtime_dir(session.uid) else {
        return Pressed::Failed(format!("The runtime folder of {} is missing or not theirs.", session.user));
    };
    let wayland = match dm::wayland_for(&session, &sessions, unresolved, || live_wayland_sockets(&runtime)) {
        Ok(socket) => socket,
        Err(why) => {
            hbb_common::log::info!("response: no message window, the session's display is unclear ({why:?})");
            return Pressed::NoUser;
        }
    };
    let xauth = dm::xauth_candidates(session.uid, &home).into_iter().find(|p| std::path::Path::new(p).is_file());
    let env = dm::session_env(&session, &home, wayland.as_deref(), xauth.as_deref());
    let me = nix::unistd::geteuid();
    let as_user = if me.is_root() {
        Some((session.uid, account.gid.as_raw()))
    } else if me.as_raw() == session.uid {
        None
    } else {
        return Pressed::Failed("Another person is signed in at the screen.".to_owned());
    };
    let body = message_body(it_name, &args.text);
    launch_any(&tools, args, &body, &env, as_user, shown)
}

/// Runs the first tool of `tools` that starts; one that can't be run
/// (no permission, gone) gives way to the next.
#[cfg(target_os = "linux")]
fn launch_any(
    tools: &[(super::desktop_message::Tool, std::path::PathBuf)],
    args: &MessageArgs,
    body: &str,
    env: &[(&'static str, String)],
    as_user: Option<(u32, u32)>,
    shown: impl FnOnce(),
) -> Pressed {
    use super::desktop_message as dm;
    let mut shown = Some(shown);
    let mut last = Pressed::Failed("Neither zenity nor kdialog is installed.".to_owned());
    for (tool, path) in tools {
        // zenity ends itself at the limit; a few seconds more for it to do so
        let limit = Duration::from_secs(args.wait_seconds)
            + if *tool == dm::Tool::Zenity { Duration::from_secs(5) } else { Duration::ZERO };
        let tool_args = dm::args(*tool, &args.title, body, args.wait_seconds);
        match launch(*tool, path, &tool_args, env, as_user, limit, &mut shown) {
            Launched::NotStarted(err) if matches!(err.kind(), std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::NotFound) => {
                last = Pressed::Failed(format!("{} did not start: {err}", tool.program()));
            }
            Launched::NotStarted(err) => return Pressed::Failed(format!("{} did not start: {err}", tool.program())),
            Launched::Ended(pressed) => return pressed,
        }
    }
    last
}

/// What came of starting a tool.
#[cfg(target_os = "linux")]
enum Launched {
    NotStarted(std::io::Error),
    Ended(Pressed),
}

/// Runs the dialog tool `path` with `tool_args` and only the variables
/// `env`, as `as_user` (uid, gid) when given: supplementary groups cleared
/// first, then the group, then the user, and the tool doesn't start when
/// any of these fails. It waits at most `limit`; a tool still open then is
/// ended and reaped. `shown` runs once the tool started.
#[cfg(target_os = "linux")]
fn launch(
    tool: super::desktop_message::Tool,
    path: &std::path::Path,
    tool_args: &[String],
    env: &[(&'static str, String)],
    as_user: Option<(u32, u32)>,
    limit: Duration,
    shown: &mut Option<impl FnOnce()>,
) -> Launched {
    use super::desktop_message::{self as dm, Closed};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(path);
    cmd.args(tool_args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some((uid, gid)) = as_user {
        // Raw system calls only: the child of a fork may run nothing that
        // isn't async-signal-safe, and libc's wrappers make no such promise
        let drop = move || -> std::io::Result<()> {
            use nix::libc;
            let call = |rc: libc::c_long| if rc == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) };
            unsafe {
                call(libc::syscall(libc::SYS_setgroups, 0 as libc::size_t, std::ptr::null::<libc::gid_t>()))?;
                call(libc::syscall(libc::SYS_setgid, gid as libc::gid_t))?;
                call(libc::syscall(libc::SYS_setuid, uid as libc::uid_t))?;
            }
            Ok(())
        };
        // Runs in the child before exec; any error ends the child before
        // the tool runs and comes back from spawn
        unsafe {
            cmd.pre_exec(drop);
        }
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => return Launched::NotStarted(err),
    };
    if let Some(shown) = shown.take() {
        shown();
    }
    let start = Instant::now();
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break dm::closed(tool, status.code(), false),
            Ok(None) if start.elapsed() >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                break dm::closed(tool, None, true);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(err) => break Closed::Failed(format!("{}: {err}", tool.program())),
        }
    };
    Launched::Ended(match ended {
        Closed::Ok => Pressed::Ok,
        Closed::TimedOut => Pressed::TimedOut,
        Closed::Failed(why) => Pressed::Failed(why),
    })
}

#[cfg(not(any(windows, target_os = "linux")))]
fn show_platform(_args: &MessageArgs, _it_name: &str, _shown: impl FnOnce()) -> Pressed {
    Pressed::Failed("This platform doesn't show the message window.".to_owned())
}

/// The data of a message result: when it was shown, and pressed.
pub fn message_data(shown_at: &str, confirmed_at: Option<&str>) -> Value {
    match confirmed_at {
        Some(at) => json!({"shown_at": shown_at, "confirmed_at": at}),
        None => json!({"shown_at": shown_at}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake dialog program in a folder of its own: it writes its
    /// arguments, its environment and its pid, then runs `then`.
    #[cfg(target_os = "linux")]
    fn fake_tool(name: &str, then: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("nd-dialog-{}-{name}-{}", std::process::id(), then.len()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(
            &path,
            format!("#!/bin/sh\n[ \"$1\" = --nd-settle ] && exit 0\necho $$ > \"$OUT/pid\"\nprintf '%s\\n' \"$@\" > \"$OUT/args\"\nenv > \"$OUT/env\"\n{then}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        settle(&path);
        (dir, path)
    }

    /// A fork in another test's thread can hold a script just written open
    /// for writing a moment longer ("Text file busy"): run it once until
    /// that's over, so the test's own start never meets it.
    #[cfg(target_os = "linux")]
    fn settle(path: &std::path::Path) {
        for _ in 0..200 {
            match std::process::Command::new(path).arg("--nd-settle").status() {
                Err(err) if err.raw_os_error() == Some(26) => std::thread::sleep(Duration::from_millis(5)),
                _ => break,
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn pressed_name(p: &Pressed) -> &'static str {
        match p {
            Pressed::Ok => "ok",
            Pressed::TimedOut => "timeout",
            Pressed::Failed(_) => "failed",
            Pressed::NoUser => "no user",
        }
    }

    #[cfg(target_os = "linux")]
    fn ended(launched: Launched) -> Pressed {
        match launched {
            Launched::Ended(p) => p,
            Launched::NotStarted(err) => panic!("did not start: {err}"),
        }
    }

    /// neodeskapp/neodesk#977: the real launch path with a fake dialog:
    /// only the session's variables, the title as one argument, OK, the
    /// tool's own time limit, the app's time limit with the tool ended and
    /// reaped.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_dialog_runs_with_only_the_session_environment_and_ends_as_it_says() {
        use super::super::desktop_message::{self as dm, Tool};
        std::env::set_var("ND_DIALOG_TEST_SERVICE_ONLY", "proxy-secret");
        let session = dm::parse_session("2", "User=1000\nName=anna\nType=x11\nClass=user\nState=active\nDisplay=:1\n");
        for (code, want) in [("exit 0", "ok"), ("exit 5", "timeout"), ("exit 1", "failed")] {
            let (dir, path) = fake_tool("zenity", code);
            let mut env = dm::session_env(&session, "/home/anna", None, None);
            env.push(("OUT", dir.to_string_lossy().into_owned()));
            let args = dm::args(Tool::Zenity, "-platform", "From your IT\n\nHello", 30);
            let mut shown = false;
            let pressed = ended(launch(Tool::Zenity, &path, &args, &env, None, Duration::from_secs(20), &mut Some(|| shown = true)));
            assert!(shown);
            assert_eq!(pressed_name(&pressed), want, "{code}");
            let seen_env = std::fs::read_to_string(dir.join("env")).unwrap();
            assert!(!seen_env.contains("ND_DIALOG_TEST_SERVICE_ONLY"), "{seen_env}");
            assert!(seen_env.lines().any(|l| l == format!("PATH={}", dm::TOOL_PATH)), "{seen_env}");
            assert!(seen_env.lines().any(|l| l == "DISPLAY=:1"), "{seen_env}");
            let seen_args = std::fs::read_to_string(dir.join("args")).unwrap();
            assert!(seen_args.lines().any(|l| l == "--title=-platform"), "{seen_args}");
            let _ = std::fs::remove_dir_all(&dir);
        }
        // kdialog has no time limit of its own: the app ends it and reaps it
        let (dir, path) = fake_tool("kdialog", "exec sleep 30");
        let env = vec![("PATH", dm::TOOL_PATH.to_owned()), ("OUT", dir.to_string_lossy().into_owned())];
        let started = Instant::now();
        let pressed = ended(launch(Tool::Kdialog, &path, &dm::args(Tool::Kdialog, "T", "x", 1), &env, None, Duration::from_millis(500), &mut Some(|| {})));
        assert!(matches!(pressed, Pressed::TimedOut));
        assert!(started.elapsed() < Duration::from_secs(10));
        let pid = std::fs::read_to_string(dir.join("pid")).unwrap();
        assert!(!std::path::Path::new(&format!("/proc/{}", pid.trim())).exists(), "the tool is ended and reaped");
        let _ = std::fs::remove_dir_all(&dir);
        std::env::remove_var("ND_DIALOG_TEST_SERVICE_ONLY");
    }

    /// The tool runs as the person with no other group, or not at all: as
    /// root the groups, the group and the user are set in that order; when
    /// that fails (not root), the tool never runs and no window shows.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_dialog_runs_as_the_person_with_their_group_only_or_not_at_all() {
        use std::os::unix::fs::PermissionsExt;
        use super::super::desktop_message::{self as dm, Tool};
        let (dir, path) = fake_tool("zenity", "id -u > \"$OUT/uid\"; id -G > \"$OUT/groups\"; exit 0");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        let env = vec![("PATH", dm::TOOL_PATH.to_owned()), ("OUT", dir.to_string_lossy().into_owned())];
        let args = dm::args(Tool::Zenity, "T", "x", 5);
        let launched = launch(Tool::Zenity, &path, &args, &env, Some((65534, 65534)), Duration::from_secs(20), &mut Some(|| {}));
        if nix::unistd::geteuid().is_root() {
            assert_eq!(pressed_name(&ended(launched)), "ok");
            assert_eq!(std::fs::read_to_string(dir.join("uid")).unwrap().trim(), "65534");
            assert_eq!(std::fs::read_to_string(dir.join("groups")).unwrap().trim(), "65534", "no supplementary group");
        } else {
            assert!(matches!(launched, Launched::NotStarted(_)), "not root: the drop fails and nothing runs");
            assert!(!dir.join("pid").exists(), "the tool never ran");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A zenity that can't be run gives way to kdialog.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_tool_that_cannot_start_gives_way_to_the_next() {
        use std::os::unix::fs::PermissionsExt;
        use super::super::desktop_message::{self as dm, Tool};
        let (dir, kdialog) = fake_tool("kdialog", "exit 0");
        let zenity = dir.join("zenity");
        std::fs::write(&zenity, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&zenity, std::fs::Permissions::from_mode(0o644)).unwrap();
        let env = vec![("PATH", dm::TOOL_PATH.to_owned()), ("OUT", dir.to_string_lossy().into_owned())];
        let message = MessageArgs { title: "T".into(), text: "x".into(), wait_seconds: 5 };
        let mut shown = 0;
        let pressed = launch_any(&[(Tool::Zenity, zenity), (Tool::Kdialog, kdialog)], &message, "x", &env, None, || shown += 1);
        assert_eq!(pressed_name(&pressed), "ok");
        assert_eq!(shown, 1);
        assert!(std::fs::read_to_string(dir.join("args")).unwrap().contains("--msgbox="), "kdialog ran");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The tools are files anyone may run: a zenity only its owner can run
    /// (0700) or none can (0644) doesn't hide kdialog.
    #[cfg(target_os = "linux")]
    #[test]
    fn only_a_tool_anyone_can_run_counts() {
        use std::os::unix::fs::PermissionsExt;
        use super::super::desktop_message::{find_tools, Tool};
        let (dir, kdialog) = fake_tool("kdialog", "exit 0 ");
        let zenity = dir.join("zenity");
        std::fs::write(&zenity, "#!/bin/sh\nexit 0\n").unwrap();
        for mode in [0o644, 0o700] {
            std::fs::set_permissions(&zenity, std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(find_tools(&[dir.as_path()], is_executable), vec![(Tool::Kdialog, kdialog.clone())], "{mode:o}");
        }
        std::fs::set_permissions(&zenity, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_tools(&[dir.as_path()], is_executable), vec![(Tool::Zenity, zenity), (Tool::Kdialog, kdialog)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stalled loginctl ends at the deadline and is reaped; a program
    /// that left a descendant holding its output is given up at the
    /// deadline too; a quick one gives its output.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_stalled_session_lookup_ends_at_its_deadline() {
        let (dir, slow) = fake_tool("loginctl", "exec sleep 30");
        let mut cmd = std::process::Command::new(&slow);
        cmd.env_clear().env("OUT", &dir);
        let started = Instant::now();
        assert!(output_until(cmd, Instant::now() + Duration::from_millis(300)).is_none());
        assert!(started.elapsed() < Duration::from_secs(5));
        let pid = std::fs::read_to_string(dir.join("pid")).unwrap();
        assert!(!std::path::Path::new(&format!("/proc/{}", pid.trim())).exists(), "ended and reaped");
        // The program exits at once, a descendant keeps its output open
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.args(["-c", "sleep 30 & echo partial"]).env_clear();
        let started = Instant::now();
        assert!(output_until(cmd, Instant::now() + Duration::from_millis(500)).is_none());
        assert!(started.elapsed() < Duration::from_secs(5), "the read is bounded by the deadline");
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.args(["-c", "echo 2 1000 anna seat0"]).env_clear();
        let out = output_until(cmd, Instant::now() + Duration::from_secs(5)).unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "2 1000 anna seat0");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The whole lookup has one deadline, however many sessions are slow;
    /// loginctl gets --no-pager; a session it can't describe is noted.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_session_lookup_has_one_deadline() {
        let (dir, loginctl) = fake_tool(
            "loginctl",
            r#"case "$*" in *list-sessions*) printf '2 1000 anna seat0\n3 1000 anna seat0\n4 1000 anna seat0\n';; *show-session\ 3*) exit 1;; *show-session\ 4*) printf 'User=1000\nName=anna\nSeat=seat0\nType=tty\nClass=user\nState=online\n';; *show-session*) sleep "${DELAY:-0}"; printf 'Id=2\nUser=1000\nName=anna\nSeat=seat0\nType=x11\nClass=user\nState=active\nDisplay=:1\n';; esac"#,
        );
        // loginctl runs with an empty environment: wrappers give the fake
        // its folder and its delay
        let wrapper = |name: &str, delay: u32| {
            use std::os::unix::fs::PermissionsExt;
            let path = dir.join(name);
            let script = format!("#!/bin/sh\nOUT=\"{}\" DELAY={delay} exec \"{}\" \"$@\"\n", dir.display(), loginctl.display());
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            settle(&path);
            path
        };
        // Each description takes 2 s; the lookup gives up at 1 s in all
        let started = Instant::now();
        assert!(discover_sessions(&wrapper("slow", 2), Instant::now() + Duration::from_secs(1)).is_none());
        assert!(started.elapsed() < Duration::from_millis(2500), "{:?}", started.elapsed());
        // Quick: two described, one (3) not
        let found = discover_sessions(&wrapper("quick", 0), Instant::now() + Duration::from_secs(5)).expect("sessions");
        assert_eq!(found.chosen.display, ":1");
        assert!(found.unresolved, "session 3 wasn't described");
        assert_eq!(std::fs::read_to_string(dir.join("args")).unwrap().lines().next(), Some("--no-pager"));
        let _ = std::fs::remove_dir_all(&dir);
    }


    /// Only a runtime folder of the person's own counts, never a symlink.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_runtime_folder_must_be_the_persons_own() {
        let me = nix::unistd::geteuid().as_raw();
        let mine = std::path::PathBuf::from(format!("/run/user/{me}"));
        if std::fs::symlink_metadata(&mine).map_or(false, |m| m.is_dir()) {
            assert_eq!(runtime_dir(me), Some(mine));
        }
        // Nobody has uid 4000000000's folder
        assert_eq!(runtime_dir(4_000_000_000), None);
    }

    /// A socket counts only when it answers; a regular file or a dead
    /// socket named wayland-0 doesn't; a socket whose queue is full can't
    /// be told, which refuses at once instead of waiting.
    #[cfg(target_os = "linux")]
    #[test]
    fn only_a_live_wayland_socket_counts() {
        use std::os::unix::io::AsRawFd;
        let dir = std::env::temp_dir().join(format!("nd-runtime-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("wayland-0"), "stale").unwrap();
        let live = std::os::unix::net::UnixListener::bind(dir.join("wayland-1")).unwrap();
        // A dead socket: bound, never listening (a listener dropped here
        // could live on a moment in another test's forked child)
        unsafe {
            use nix::libc;
            use std::os::unix::ffi::OsStrExt;
            let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
            let mut addr: libc::sockaddr_un = std::mem::zeroed();
            addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
            for (d, b) in addr.sun_path.iter_mut().zip(dir.join("wayland-2").as_os_str().as_bytes()) {
                *d = *b as libc::c_char;
            }
            let len = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
            assert_eq!(libc::bind(fd, &addr as *const libc::sockaddr_un as *const libc::sockaddr, len), 0);
            libc::close(fd);
        }
        std::fs::write(dir.join("wayland-1.lock"), "").unwrap();
        assert_eq!(live_wayland_sockets(&dir), Ok(vec!["wayland-1".to_owned()]));
        // Nobody accepts and each probe's connection stays queued: the
        // queue fills and the next connect can't tell
        unsafe { nix::libc::listen(live.as_raw_fd(), 0) };
        let started = Instant::now();
        let mut probes = 0;
        while probe_socket(&dir.join("wayland-1")) == Probe::Live && probes < 64 {
            probes += 1;
        }
        assert_eq!(probe_socket(&dir.join("wayland-1")), Probe::Unknown);
        assert_eq!(live_wayland_sockets(&dir), Err(super::super::desktop_message::NoDisplay::Ambiguous));
        assert!(started.elapsed() < Duration::from_secs(5), "no connect waited");
        drop(live);
        let _ = std::fs::remove_dir_all(&dir);
    }

    use std::cell::RefCell;
    use std::collections::BTreeMap;

    /// Sessions by ID with their kinds; `stubborn` ones don't close when
    /// told to.
    #[derive(Default)]
    struct FakeSessions {
        open: RefCell<BTreeMap<i32, &'static str>>,
        stubborn: Vec<i32>,
        told: RefCell<Vec<i32>>,
    }

    impl Sessions for FakeSessions {
        fn alive(&self) -> Vec<i32> {
            self.open.borrow().keys().copied().collect()
        }
        fn kinds(&self, ids: &[i32]) -> Vec<&'static str> {
            ids.iter().filter_map(|id| self.open.borrow().get(id).copied()).collect()
        }
        fn disconnect(&self, ids: Vec<i32>) {
            self.told.borrow_mut().extend(&ids);
            self.open.borrow_mut().retain(|id, _| !ids.contains(id) || self.stubborn.contains(id));
        }
    }

    fn fake(open: &[(i32, &'static str)], stubborn: &[i32]) -> FakeSessions {
        FakeSessions {
            open: RefCell::new(open.iter().copied().collect()),
            stubborn: stubborn.to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn end_sessions_ends_each_kind_and_says_how_many() {
        let ms = Duration::from_millis(1);
        let sessions = fake(&[(7, "remote"), (8, "file"), (9, "remote"), (10, "shell")], &[]);
        let o = end_sessions_with(&sessions, Duration::from_millis(50), ms);
        assert_eq!(o.outcome, "done");
        assert_eq!(o.data, json!({"ended": 4, "kinds": ["file", "remote", "shell"]}));
        assert_eq!(*sessions.told.borrow(), vec![7, 8, 9, 10]);
        assert!(sessions.alive().is_empty());
        // Nothing open: done, nothing told
        let none = fake(&[], &[]);
        let o = end_sessions_with(&none, Duration::from_millis(50), ms);
        assert_eq!(o.data, json!({"ended": 0, "kinds": []}));
        assert!(none.told.borrow().is_empty());
        // A session that doesn't close in time: failed, and how many stayed
        let sessions = fake(&[(1, "remote"), (2, "camera")], &[2]);
        let o = end_sessions_with(&sessions, Duration::from_millis(20), ms);
        assert_eq!(o.outcome, "failed");
        assert!(o.message.starts_with("1 of 2 sessions were still open"), "{}", o.message);
    }

    #[test]
    fn a_lock_is_done_only_when_every_session_is_locked() {
        assert_eq!(lock_result(0, 0).code, code::NO_USER_SESSION);
        assert_eq!(lock_result(2, 2).outcome, "done");
        assert_eq!(lock_result(2, 2).data["locked"], 2);
        // One session of two stayed open (a desktop without a locker, a
        // second RDP session): not done
        let partly = lock_result(2, 1);
        assert_eq!(partly.outcome, "failed");
        assert_eq!(partly.message, "1 of 2 sessions locked.");
        assert_eq!(lock_result(1, 0).outcome, "failed");
    }

    #[test]
    fn the_body_puts_the_sender_above_the_text_as_it_came() {
        let text = "Visit https://example.com <b>now</b>\nsecond line";
        let body = message_body("Example Ltd", text);
        let (sender, rest) = body.split_once("\n\n").unwrap();
        assert_eq!(rest, text);
        assert!(sender.contains("Example Ltd"));
        assert!(!sender.contains("{}"));
        assert!(!message_body("", "x").contains("()"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_graphical_sessions_are_locked() {
        let list = "  2 1000 alice seat0 tty2\n  5 1001 bob - pts/0\nc1 0 root - -\n";
        let kinds = |id: &str| match id {
            "2" => "wayland\n".to_owned(),
            "5" => "tty".to_owned(),
            _ => "unspecified".to_owned(),
        };
        assert_eq!(graphical_sessions(list, kinds), vec!["2".to_owned()]);
    }
}
