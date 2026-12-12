//! Whether this `--server` may open a terminal: always as an ordinary
//! account, as root only while the root desktop it was started for is the
//! active local session (terminal_session.rs has the rules).

#[path = "terminal_session.rs"]
mod terminal_session;

pub(crate) use terminal_session::LOGIND_SESSION_ARG;
use terminal_session::{
    root_desktop_display, terminal_rule, DisplayCheck, TerminalRule, SESSION_PROPERTIES,
};

use super::CMD_LOGINCTL;
use dbus::{
    blocking::{stdintf::org_freedesktop_dbus::Properties, Connection},
    Path,
};
use hbb_common::{
    anyhow::{ensure, Context},
    timeout, tokio, users, whoami, ResultType,
};

const SESSION_LOOKUP_TIMEOUT_MS: u64 = 2_000;
const DBUS_TIMEOUT: std::time::Duration =
    std::time::Duration::from_millis(SESSION_LOOKUP_TIMEOUT_MS);
const LOGIN1: &str = "org.freedesktop.login1";
const LOGIN1_PATH: &str = "/org/freedesktop/login1";

/// Whether a terminal of this process's account may open now.
pub(crate) async fn is_allowed() -> ResultType<bool> {
    let arg = std::env::args_os().nth(2).unwrap_or_default();
    is_allowed_for(
        arg.to_str().filter(|_| crate::is_server()),
        users::get_effective_uid(),
    )
    .await
}

/// [`is_allowed`] for a server started with `arg` after `--server`,
/// running as `euid`.
pub(crate) async fn is_allowed_for(arg: Option<&str>, euid: u32) -> ResultType<bool> {
    let id = match terminal_rule(arg, euid) {
        TerminalRule::Allow => return Ok(true),
        // The service started this server for a login screen
        TerminalRule::Refuse => return Ok(false),
        TerminalRule::CheckRootDesktop(id) => id,
    };
    let mut cmd = tokio::process::Command::new(CMD_LOGINCTL.as_str());
    cmd.kill_on_drop(true).args(["show-session", "--all"]);
    for field in SESSION_PROPERTIES {
        cmd.args(["-p", field]);
    }
    cmd.args(["--", id]);
    let output = timeout(SESSION_LOOKUP_TIMEOUT_MS, cmd.output())
        .await
        .context("loginctl show-session timed out")?
        .context("could not run loginctl show-session")?;
    let status = output.status;
    ensure!(
        status.success(),
        "loginctl show-session failed ({status}): {}",
        String::from_utf8_lossy(&output.stderr).trim_end()
    );
    let properties = std::str::from_utf8(&output.stdout)?;
    let display = std::env::var("DISPLAY").ok();
    let hostname = whoami::fallible::hostname().ok();
    match root_desktop_display(properties, id, display.as_deref(), hostname.as_deref()) {
        Some(DisplayCheck::Matched) => Ok(true),
        Some(DisplayCheck::SocketSession { number, session }) => {
            Ok(local_x11_session(number).await? == session)
        }
        None => Ok(false),
    }
}

/// The logind session of the root X server on the local socket `number`.
async fn local_x11_session(number: u32) -> ResultType<String> {
    timeout(SESSION_LOOKUP_TIMEOUT_MS, async {
        // The socket stays open until logind answered, so the X server's
        // process ID can't go to another process meanwhile
        let (pid, _socket) = local_x11_peer(number).await?;
        tokio::task::spawn_blocking(move || x11_peer_logind_session(pid)).await?
    })
    .await
    .context("X11 session lookup timed out")?
}

async fn local_x11_peer(number: u32) -> ResultType<(u32, tokio::net::UnixStream)> {
    use std::io::ErrorKind::{ConnectionRefused, NotFound};
    let path = format!("/tmp/.X11-unix/X{number}");
    let mut peer = None;
    // X11 listens on the abstract and the file name; where both answer they
    // have to be the same server
    for name in [format!("\0{path}"), path] {
        let socket = match tokio::net::UnixStream::connect(name).await {
            Ok(socket) => socket,
            Err(err) if matches!(err.kind(), NotFound | ConnectionRefused) => continue,
            Err(err) => return Err(err.into()),
        };
        let cred = socket.peer_cred()?;
        ensure!(cred.uid() == 0, "the local X11 server does not run as root");
        let pid = cred
            .pid()
            .filter(|&p| p > 0)
            .context("the local X11 socket has no peer PID")? as u32;
        if let Some((previous, _)) = &peer {
            ensure!(*previous == pid, "the local X11 sockets have different servers");
        } else {
            peer = Some((pid, socket));
        }
    }
    peer.context("no local X11 socket for the root desktop")
}

fn x11_peer_logind_session(pid: u32) -> ResultType<String> {
    let bus = Connection::new_system()?;
    let manager = bus.with_proxy(LOGIN1, LOGIN1_PATH, DBUS_TIMEOUT);
    let (path,): (Path<'static>,) =
        manager.method_call("org.freedesktop.login1.Manager", "GetSessionByPID", (pid,))?;
    let session = bus.with_proxy(LOGIN1, path, DBUS_TIMEOUT);
    const SESSION: &str = "org.freedesktop.login1.Session";
    let id: String = session.get(SESSION, "Id")?;
    ensure!(
        session.get::<String>(SESSION, "State")? == "active",
        "the local X11 server's session is not active"
    );
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The terminal path of a server the service marked for a login screen:
    /// no terminal, as root or as the greeter's account, and logind is not
    /// asked. An ordinary account's server opens its account's terminal.
    #[tokio::test]
    async fn a_marked_login_screen_server_refuses_a_terminal() {
        for euid in [0, 120] {
            assert!(!is_allowed_for(Some(LOGIND_SESSION_ARG), euid).await.unwrap(), "{euid}");
        }
        assert!(is_allowed_for(None, 1000).await.unwrap());
        let refused = crate::server::terminal_desktop::session_check_error(&is_allowed_for(Some(LOGIND_SESSION_ARG), 120).await);
        assert_eq!(
            refused,
            Some("Remote terminal access requires an active desktop session")
        );
    }
}
