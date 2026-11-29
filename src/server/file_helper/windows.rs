//! The file helper on Windows: created with the shell account's S4U token
//! (headless/windows.rs; SYSTEM's own token only when the device was joined
//! to take SYSTEM), on a duplex named pipe whose DACL lets only that
//! account and SYSTEM open it. The pipe's name goes on the helper's
//! command line; it carries nothing a guess could use, as only the account
//! may connect and the pipe takes one client.

use std::ffi::c_void;

use hbb_common::{
    anyhow::anyhow,
    log,
    tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer},
    ResultType,
};

use crate::ipc::ConnectionTmpl;
use crate::server::terminal_helper::{self, UserToken};

type Handle = isize;

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn TerminateProcess(process: Handle, code: u32) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn DuplicateTokenEx(
        token: Handle,
        access: u32,
        attributes: *const c_void,
        level: u32,
        kind: u32,
        new_token: *mut Handle,
    ) -> i32;
}

/// TOKEN_ALL_ACCESS
const TOKEN_ALL_ACCESS: u32 = 0x000F_01FF;
/// SecurityImpersonation
const SECURITY_IMPERSONATION: u32 = 2;
/// TokenPrimary
const TOKEN_PRIMARY: u32 = 1;

/// This process's own token (SYSTEM) as a primary token, for a helper of
/// a device joined to run its shell as SYSTEM.
fn own_primary_token() -> ResultType<Handle> {
    let mut token: Handle = 0;
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut token) } == 0 {
        return Err(anyhow!("no process token: {}", std::io::Error::last_os_error()));
    }
    let mut primary: Handle = 0;
    let ok = unsafe {
        DuplicateTokenEx(token, TOKEN_ALL_ACCESS, std::ptr::null(), SECURITY_IMPERSONATION, TOKEN_PRIMARY, &mut primary)
    };
    unsafe { CloseHandle(token) };
    if ok == 0 {
        return Err(anyhow!("no primary token: {}", std::io::Error::last_os_error()));
    }
    Ok(primary)
}

/// The running helper: ends with the session (the bridge drops it).
pub struct Helper {
    process: Handle,
    pub pid: u32,
}

impl Drop for Helper {
    fn drop(&mut self) {
        unsafe {
            TerminateProcess(self.process, 0);
            CloseHandle(self.process);
        }
    }
}

/// Starts the helper as `user` on a new pipe; the pipe's server end comes
/// back unconnected (wait for the helper with `connect().await`).
pub fn spawn(user: &str, conn_id: i32) -> ResultType<(Helper, NamedPipeServer)> {
    let token = match crate::headless::windows::terminal_token(user).map_err(|e| anyhow!(e))? {
        Some(token) => token,
        None => own_primary_token()?,
    };
    struct Token(Handle);
    impl Drop for Token {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }
    let token = Token(token);
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = format!(r"\\.\pipe\neodesk_files_{}_{}_{}", std::process::id(), conn_id, nonce);
    let handle = terminal_helper::create_duplex_named_pipe_server(&name, UserToken::new(token.0 as usize))
        .map_err(|e| anyhow!("no pipe for the file helper: {e}"))?;
    let server = unsafe { NamedPipeServer::from_raw_handle(handle.0 as _) }
        .map_err(|e| anyhow!("the file helper's pipe: {e}"))?;
    let info = terminal_helper::launch_with_token(
        UserToken::new(token.0 as usize),
        &format!("{} {} {}", super::ARG, conn_id, name),
    )
    .map_err(|e| anyhow!("the file helper did not start as {user}: {e}"))?;
    log::info!("NeoDesk Headless: file helper {} runs as {user}", info.pid);
    Ok((Helper { process: info.handle.0 as Handle, pid: info.pid }, server))
}

/// Waits for the helper on its pipe and frames the connection.
pub async fn connected(server: NamedPipeServer) -> ResultType<ConnectionTmpl<NamedPipeServer>> {
    hbb_common::tokio::time::timeout(std::time::Duration::from_secs(10), server.connect())
        .await
        .map_err(|_| anyhow!("the file helper did not connect"))??;
    Ok(ConnectionTmpl::new(server))
}

/// `neodesk --file-helper <conn id> <pipe>`: the helper itself, already
/// running as the shell account. Ends with the connection.
pub fn run(args: &[String]) {
    let conn_id = super::conn_id_of(args);
    let Some(pipe) = args.get(1).cloned() else {
        log::error!("file helper: no pipe");
        return;
    };
    super::block_on(async move {
        let client = ClientOptions::new().open(&pipe)?;
        super::serve(ConnectionTmpl::new(client), conn_id).await
    });
}
