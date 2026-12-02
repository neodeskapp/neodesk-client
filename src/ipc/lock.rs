//! The main IPC's side of the settings lock (settings_lock.rs,
//! neodeskapp/neodesk#439): who sent a message, whether that process may
//! change the locked settings, and the [`SettingsLock`] messages that
//! unlock it.

use super::{connect, Connection, Data, SettingsLock};
use crate::settings_lock::{PinCheck, Unlocked};
use hbb_common::{allow_err, bail, config::Config, log, tokio, ResultType};
use std::sync::Mutex;
use std::time::Instant;

/// The process at the other end of a main IPC connection.
pub(crate) struct Peer {
    pid: Option<u32>,
    /// Whether this process holds the lock: the server process of the
    /// installed service on Windows (LocalSystem). Elsewhere the person's
    /// own processes keep the settings, and the window keeps them locked.
    holds_lock: bool,
    /// LocalSystem, or an elevated administrator (not a token restricted
    /// with the Administrators group for deny only).
    privileged: bool,
}

/// The listener of the tests that holds the lock as the service on
/// Windows does.
#[cfg(test)]
pub(crate) const TEST_LOCKED_POSTFIX: &str = "_nd_settings_lock";

impl Peer {
    /// The peer of a connection to the listener of `postfix`.
    #[allow(unused_variables)]
    pub(crate) fn of(stream: &Connection, postfix: &str) -> Self {
        #[cfg(test)]
        if postfix == TEST_LOCKED_POSTFIX {
            return Self {
                pid: stream.peer_pid(),
                holds_lock: true,
                privileged: false,
            };
        }
        #[cfg(windows)]
        if postfix.is_empty() {
            return Self::of_windows_main(stream);
        }
        Self {
            pid: None,
            holds_lock: false,
            privileged: false,
        }
    }

    /// The peer of a connection to the main pipe on Windows.
    #[cfg(windows)]
    fn of_windows_main(stream: &Connection) -> Self {
        let pid = stream.peer_pid();
        let holds_lock = crate::platform::is_root();
        let privileged = holds_lock
            && pid.map_or(false, |pid| {
                crate::platform::windows::is_process_running_as_system(pid).unwrap_or(false)
                    || crate::platform::windows::is_process_administrator(pid)
            });
        Self {
            pid,
            holds_lock,
            privileged,
        }
    }

    /// Whether the peer may change the locked settings: always where this
    /// process holds no lock; else LocalSystem, an elevated administrator,
    /// or a process of the client that was unlocked and still runs.
    pub(crate) fn may_change_locked(&self) -> bool {
        !self.holds_lock || self.privileged || self.pid.map_or(false, is_unlocked)
    }

    /// Logs a locked change the peer may not make.
    pub(crate) fn refused(&self, what: &str) {
        log::warn!(
            "Refused {what} from the process {:?}: it is neither elevated nor unlocked",
            self.pid
        );
    }
}

/// A process of the client that was unlocked: on Windows the process
/// itself, opened with SYNCHRONIZE, which tells whether it still runs and
/// keeps its ID from going to another process meanwhile.
#[cfg(windows)]
struct Process(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
unsafe impl Send for Process {}

#[cfg(windows)]
impl Process {
    fn open(pid: u32) -> Option<Self> {
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
        unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }
            .ok()
            .map(Self)
    }

    fn runs(&self) -> bool {
        use windows::Win32::{Foundation::WAIT_TIMEOUT, System::Threading::WaitForSingleObject};
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_TIMEOUT }
    }
}

#[cfg(windows)]
impl Drop for Process {
    fn drop(&mut self) {
        unsafe { windows::Win32::Foundation::CloseHandle(self.0) }.ok();
    }
}

/// Only the tests unlock a process outside Windows, where no service
/// holds the lock.
#[cfg(not(windows))]
struct Process(u32);

#[cfg(not(windows))]
impl Process {
    fn open(pid: u32) -> Option<Self> {
        let process = Self(pid);
        process.runs().then_some(process)
    }

    fn runs(&self) -> bool {
        unsafe { hbb_common::libc::kill(self.0 as _, 0) == 0 }
    }
}

lazy_static::lazy_static! {
    static ref UNLOCKED: Mutex<Unlocked<Process>> = Mutex::new(Unlocked::default());
    static ref PIN_CHECK: Mutex<PinCheck> = Mutex::new(PinCheck::default());
}

fn is_unlocked(pid: u32) -> bool {
    UNLOCKED.lock().unwrap().holds(pid, Process::runs)
}

/// Unlocks the process `pid`, a process of the client in the session of
/// `by`. False when it is none.
fn unlock(pid: u32, by: Option<u32>) -> bool {
    #[cfg(windows)]
    {
        let session = crate::platform::windows::get_session_id_of_process;
        if by.and_then(session).is_none() || session(pid) != by.and_then(session) {
            log::warn!("Not unlocking the process {pid}: it runs in another session");
            return false;
        }
        if let Err(err) = super::ensure_peer_executable_matches_current_by_pid_opt(Some(pid), "") {
            log::warn!("Not unlocking the process {pid}: {err}");
            return false;
        }
    }
    #[cfg(not(windows))]
    let _ = by;
    match Process::open(pid) {
        Some(process) => {
            UNLOCKED.lock().unwrap().add(pid, process);
            log::info!("Unlocked the settings for the process {pid}");
            true
        }
        None => false,
    }
}

/// The holder's answer to a [`Data::SettingsLock`] message.
pub(crate) async fn serve(request: SettingsLock, stream: &mut Connection, peer: &Peer) {
    let answer = match request {
        // An elevated process (Unlock with administrator rights) unlocks
        // the window that started it
        SettingsLock::Unlock(pid) => {
            if !peer.holds_lock {
                true
            } else if peer.privileged {
                unlock(pid, peer.pid)
            } else {
                peer.refused("unlocking another process");
                false
            }
        }
        SettingsLock::Pin(pin) => {
            let pin_set = !Config::is_disable_unlock_pin() && !Config::get_unlock_pin().is_empty();
            let right = pin_set
                && PIN_CHECK
                    .lock()
                    .unwrap()
                    .check(&Config::get_unlock_pin(), &pin, Instant::now());
            if !right {
                log::warn!("Wrong unlock PIN from the process {:?}", peer.pid);
            }
            right
                && (!peer.holds_lock
                    || peer.privileged
                    || peer.pid.map_or(false, |pid| unlock(pid, Some(pid))))
        }
        SettingsLock::AskPin => {
            !Config::is_disable_unlock_pin() && !Config::get_unlock_pin().is_empty()
        }
        SettingsLock::Answer(_) => return,
    };
    allow_err!(
        stream
            .send(&Data::SettingsLock(SettingsLock::Answer(answer)))
            .await
    );
}

#[tokio::main(flavor = "current_thread")]
async fn ask(request: SettingsLock) -> ResultType<bool> {
    let mut conn = connect(1000, "").await?;
    conn.send(&Data::SettingsLock(request)).await?;
    match conn.next_timeout(3000).await? {
        Some(Data::SettingsLock(SettingsLock::Answer(answer))) => Ok(answer),
        _ => bail!("no answer to the settings lock"),
    }
}

/// From an elevated process: unlocks the window `pid` that asked for it.
pub fn unlock_process(pid: u32) -> ResultType<bool> {
    ask(SettingsLock::Unlock(pid))
}

/// Unlocks this process with the unlock PIN; false for a wrong PIN.
pub fn unlock_with_pin(pin: String) -> bool {
    ask(SettingsLock::Pin(pin)).unwrap_or(false)
}

/// Whether an unlock PIN is set.
pub fn is_unlock_pin_set() -> bool {
    ask(SettingsLock::AskPin).unwrap_or(false)
}
