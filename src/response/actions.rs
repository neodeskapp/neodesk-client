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
    let ids = crate::server::Connection::alive_conns();
    let mut kinds: Vec<&'static str> = crate::server::AUTHED_CONNS
        .lock()
        .map(|conns| {
            conns
                .iter()
                .filter(|c| ids.contains(&c.conn_id))
                .map(|c| kind_name(&c.conn_type))
                .collect()
        })
        .unwrap_or_default();
    kinds.sort();
    kinds.dedup();
    if ids.is_empty() {
        return Outcome::done(json!({"ended": 0, "kinds": []}));
    }
    crate::hbbs_http::sync::disconnect(ids.clone());
    let start = Instant::now();
    loop {
        let alive = crate::server::Connection::alive_conns();
        let left = ids.iter().filter(|id| alive.contains(id)).count();
        if left == 0 {
            return Outcome::done(json!({"ended": ids.len(), "kinds": kinds}));
        }
        if start.elapsed() >= END_WAIT {
            return Outcome::failed(
                code::FAILED,
                &format!("{left} of {} sessions were still open after {} seconds.", ids.len(), END_WAIT.as_secs()),
            );
        }
        std::thread::sleep(Duration::from_millis(200));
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

#[cfg(windows)]
fn lock_platform() -> Outcome {
    if crate::platform::get_active_username().is_empty()
        || crate::platform::windows::is_logon_ui().unwrap_or(false)
    {
        return Outcome::refused(code::NO_USER_SESSION);
    }
    if crate::platform::windows::is_locked() {
        return Outcome::done(json!({"locked": 1}));
    }
    crate::platform::windows::try_change_desktop();
    crate::platform::lock_screen();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        if crate::platform::windows::is_locked() {
            return Outcome::done(json!({"locked": 1}));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Outcome::failed(code::FAILED, "The session did not lock.")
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
        return Outcome::refused(code::NO_USER_SESSION);
    }
    let mut locked = 0;
    for id in &sessions {
        if loginctl(&["lock-session", id]).is_some() {
            locked += 1;
        }
    }
    if locked == 0 {
        return Outcome::failed(code::FAILED, "No session locked.");
    }
    Outcome::done(json!({"locked": locked}))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn lock_platform() -> Outcome {
    Outcome::refused(code::UNSUPPORTED_OS)
}

/// Whether this build shows the message window: the Windows service,
/// which shows it in the signed-in person's session.
pub fn can_message() -> bool {
    cfg!(windows) && crate::fleet::host_is_elevated()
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
    if crate::platform::get_active_username().is_empty()
        || crate::platform::windows::is_logon_ui().unwrap_or(false)
    {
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

#[cfg(not(windows))]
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

    #[test]
    fn the_body_names_the_sender_and_keeps_the_text_plain() {
        let body = message_body("Example Ltd", "Visit https://example.com <b>now</b>");
        assert!(body.ends_with("\n\nVisit https://example.com <b>now</b>"));
        assert!(body.contains("Example Ltd"));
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
