//! The processes the usage limits watch on Windows: their user's SID,
//! session, image path and start.

use std::mem::size_of;

use windows::{
    core::PWSTR,
    Win32::{
        Foundation::{CloseHandle, LocalFree, FILETIME, HANDLE, HLOCAL},
        Security::{
            Authorization::ConvertSidToStringSidW, GetTokenInformation, TokenSessionId, TokenUser,
            TOKEN_QUERY, TOKEN_USER,
        },
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
            SystemInformation::GetSystemTimeAsFileTime,
            Threading::{
                GetProcessTimes, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
                PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
    },
};

/// Closes a handle when dropped.
pub struct Owned(pub HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

#[derive(Clone, Debug)]
pub struct Process {
    pub pid: u32,
    pub session: u32,
    pub sid: String,
    pub path: String,
    /// FILETIME of its start
    pub created: u64,
}

pub fn filetime(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

pub fn now() -> u64 {
    filetime(unsafe { GetSystemTimeAsFileTime() })
}

pub fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<Owned> {
    unsafe { OpenProcess(access, false, pid) }.ok().map(Owned)
}

fn token_sid(token: HANDLE) -> Option<String> {
    let mut len = 0u32;
    unsafe {
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
        if len == 0 {
            return None;
        }
        let mut buffer = vec![0u64; (len as usize + 7) / 8];
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            len,
            &mut len,
        )
        .ok()?;
        let user = &*(buffer.as_ptr() as *const TOKEN_USER);
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text).ok()?;
        let sid = text.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        sid
    }
}

fn token_session(token: HANDLE) -> Option<u32> {
    let mut session = 0u32;
    let mut len = 0u32;
    unsafe {
        GetTokenInformation(
            token,
            TokenSessionId,
            Some((&mut session as *mut u32).cast()),
            size_of::<u32>() as u32,
            &mut len,
        )
        .ok()?;
    }
    Some(session)
}

fn inspect(pid: u32) -> Option<Process> {
    if pid == 0 || pid == 4 {
        return None;
    }
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    let path = unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
    }
    .map(|_| String::from_utf16_lossy(&buffer[..len as usize]))
    .unwrap_or_default();
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    unsafe { GetProcessTimes(process.0, &mut created, &mut exited, &mut kernel, &mut user) }
        .ok()?;
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) }.ok()?;
    let token = Owned(token);
    Some(Process {
        pid,
        session: token_session(token.0)?,
        sid: token_sid(token.0)?,
        path,
        created: filetime(created),
    })
}

/// The processes whose token NeoDesk can read: everyone's, as SYSTEM.
pub fn list() -> Vec<Process> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let snapshot = Owned(snapshot);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot.0, &mut entry).is_ok() {
            loop {
                if let Some(process) = inspect(entry.th32ProcessID) {
                    out.push(process);
                }
                if Process32NextW(snapshot.0, &mut entry).is_err() {
                    break;
                }
            }
        }
    }
    out
}

/// The folder of NeoDesk's program, which the limits leave alone.
pub fn own_dirs() -> Vec<String> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.display().to_string()))
        .into_iter()
        .collect()
}

pub fn windows_dir() -> String {
    std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned())
}
