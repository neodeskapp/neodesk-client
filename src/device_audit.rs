//! The device audit file in the app (hbb_common::audit): which process
//! writes it, the switches that turn it on, and the events only this app
//! knows of (its settings, its service).
//!
//! # Switches
//!
//! Two config options, off unless set to `Y`. The server sets them in a
//! strategy's `config_options` (hbbs_http/sync.rs), where they are managed
//! options: while the strategy sets them, nobody changes them on the
//! device. Locally only an administrator sets them (`--option`, or a
//! process unlocked like for the other locked settings, settings_lock.rs).
//! A change takes effect at the next event, without a restart.
//!
//! - [`OPTION_AUDIT_FILE`] (`nd-audit-file`): the file is written.
//! - [`OPTION_AUDIT_FILE_NAMES`] (`nd-audit-file-names`): file transfers
//!   carry the folder and the largest file's name. File names are personal
//!   data; without it a transfer has its direction, count and size.
//!
//! # Who writes
//!
//! Only a process with full rights writes the file (root, or LocalSystem
//! on Windows), so a person without them can't change or delete it:
//!
//! - Windows: the service and the server process it starts, both
//!   LocalSystem. A client that isn't installed writes nothing.
//! - Linux and macOS: sessions are handled by the server process in the
//!   person's session (the session host), which runs as that person. It
//!   hands its events to the root service over the service's IPC
//!   (`Data::DeviceAudit`), which takes them only from the session host it
//!   started and only for what happens in a session
//!   ([`DeviceEvent::may_be_forwarded`]). The root service writes them,
//!   its own start and stop, and the changes of settings.
//! - NeoDesk Headless: its server process runs as root and writes itself.

use hbb_common::{
    audit::{
        self, AccessChange, AuditSetting, Context, DeviceEvent, Elevation, EndReason,
        PasswordChange, Pipeline, Product, Record, Refusal, ServerSetting,
    },
    config::{self, keys, Config},
    log,
};
use std::sync::OnceLock;
use std::time::Duration;

pub use crate::hbbs_http::sync::{OPTION_AUDIT_FILE, OPTION_AUDIT_FILE_NAMES};

pub fn enabled() -> bool {
    Config::get_option(OPTION_AUDIT_FILE) == "Y"
}

pub fn file_names() -> bool {
    Config::get_option(OPTION_AUDIT_FILE_NAMES) == "Y"
}

/// Where this process's events go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// This process writes the file.
    Write,
    /// This process hands its events to the root service.
    Forward,
    /// Nobody here can write the file.
    Off,
}

/// The mode of a process: `privileged` (root, LocalSystem), `installed`
/// (a service runs that could write) on `os`.
pub fn mode_for(os: &str, privileged: bool, installed: bool) -> Mode {
    match (os, privileged, installed) {
        (_, true, _) => Mode::Write,
        ("linux" | "macos", false, true) => Mode::Forward,
        _ => Mode::Off,
    }
}

fn mode() -> Mode {
    mode_for(
        std::env::consts::OS,
        crate::platform::is_root(),
        crate::platform::is_installed(),
    )
}

/// Whether the settings watcher runs in this process: in the process that
/// holds the device's settings as they change. On Linux and macOS that is
/// the root service, which the session host keeps in sync; on Windows and
/// in NeoDesk Headless it is the server process, which takes the window's
/// and the server's changes.
pub fn watcher_here(os: &str, headless: bool, service_process: bool, privileged: bool) -> bool {
    if !privileged {
        return false;
    }
    match os {
        "linux" if headless => !service_process,
        "linux" | "macos" => service_process,
        "windows" => !service_process,
        _ => false,
    }
}

static PIPELINE: OnceLock<Option<Pipeline>> = OnceLock::new();

fn pipeline() -> Option<&'static Pipeline> {
    PIPELINE
        .get_or_init(|| match mode() {
            Mode::Write => Some(Pipeline::start(
                audit::FileDeliver::new(audit::FileSink::new(audit::file::dir()), context),
                audit::pipeline::DEFAULT_CAPACITY,
            )),
            Mode::Forward => Some(Pipeline::start(
                Forward::default(),
                audit::pipeline::DEFAULT_CAPACITY,
            )),
            Mode::Off => None,
        })
        .as_ref()
}

/// Records `event` when the audit file is on. Never waits.
pub fn emit(event: DeviceEvent) {
    if enabled() {
        submit(event);
    }
}

fn submit(event: DeviceEvent) {
    if let Some(p) = pipeline() {
        p.submit(Record::now(event));
    }
}

/// The envelope of every line, read when it is written.
pub fn context() -> Context {
    let os = match std::env::consts::OS {
        "macos" => "macos",
        "windows" => "windows",
        _ => "linux",
    };
    Context {
        device_id: Config::get_id(),
        host_name: crate::common::whoami_hostname(),
        os: os.to_owned(),
        product: product(),
        version: crate::VERSION.to_owned(),
        rendezvous: Config::get_rendezvous_server(),
        relay: Config::get_option(keys::OPTION_RELAY_SERVER),
        api: crate::common::get_api_server(
            Config::get_option(keys::OPTION_API_SERVER),
            Config::get_option(keys::OPTION_CUSTOM_RENDEZVOUS_SERVER),
        ),
        file_names: file_names(),
    }
}

/// Which app this is: Headless, the installed Companion (`companion=Y`),
/// another incoming-only build, or NeoDesk Desktop.
pub fn product() -> Product {
    product_of(
        crate::headless::ENABLED,
        config::is_permanent_incoming_only(),
        crate::onboard::is_installed_companion(),
    )
}

pub fn product_of(headless: bool, incoming_only: bool, companion: bool) -> Product {
    match (headless, incoming_only, companion) {
        (true, _, _) => Product::Headless,
        (false, _, true) => Product::Companion,
        (false, true, false) => Product::Support,
        (false, false, false) => Product::Desktop,
    }
}

/// The service started: written by the service process.
pub fn service_started() {
    emit(DeviceEvent::ServiceStarted);
}

/// The service stops: written and waited for (up to two seconds), once.
pub fn service_stopped() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if enabled() {
            submit(DeviceEvent::ServiceStopped);
            if let Some(p) = pipeline() {
                p.flush(Duration::from_secs(2));
            }
        }
    });
}

/// On Linux and macOS a service is stopped with SIGTERM, which ends the
/// process before any code of its own runs. This writes the stop first,
/// then ends the process as SIGTERM would.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn stop_on_sigterm() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static TERM: AtomicBool = AtomicBool::new(false);
    extern "C" fn on_term(_: hbb_common::libc::c_int) {
        TERM.store(true, Ordering::SeqCst);
    }
    unsafe {
        hbb_common::libc::signal(
            hbb_common::libc::SIGTERM,
            on_term as extern "C" fn(hbb_common::libc::c_int) as hbb_common::libc::sighandler_t,
        );
    }
    std::thread::Builder::new()
        .name("device-audit-term".to_owned())
        .spawn(|| loop {
            if TERM.load(Ordering::SeqCst) {
                service_stopped();
                std::process::exit(0);
            }
            std::thread::sleep(Duration::from_millis(100));
        })
        .ok();
}

/// The settings the watcher compares. The password is kept as a SHA-256
/// of its stored form: the watcher must tell a change, never the value.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde_derive::Serialize, serde_derive::Deserialize)]
pub struct Settings {
    pub password: String,
    pub approve_mode: String,
    pub verification_method: String,
    pub rendezvous: String,
    pub relay: String,
    pub api: String,
    pub audit_file: bool,
    pub audit_file_names: bool,
}

impl Settings {
    fn read() -> Self {
        let (storage, _) = Config::get_local_permanent_password_storage_and_salt();
        Self {
            password: fingerprint(&storage),
            approve_mode: Config::get_option(keys::OPTION_APPROVE_MODE),
            verification_method: Config::get_option(keys::OPTION_VERIFICATION_METHOD),
            rendezvous: Config::get_option(keys::OPTION_CUSTOM_RENDEZVOUS_SERVER),
            relay: Config::get_option(keys::OPTION_RELAY_SERVER),
            api: Config::get_option(keys::OPTION_API_SERVER),
            audit_file: enabled(),
            audit_file_names: file_names(),
        }
    }
}

/// SHA-256 of a stored password in hex; empty for no password.
pub fn fingerprint(storage: &str) -> String {
    use hbb_common::sha2::{Digest, Sha256};
    if storage.is_empty() {
        return String::new();
    }
    Sha256::digest(storage.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What changed from `old` to `new`, as events. Switching the audit file
/// on comes first, so the changes made with it are in the file; switching
/// it off comes last and is the file's last line.
pub fn diff(old: &Settings, new: &Settings) -> Vec<DeviceEvent> {
    let mut out = Vec::new();
    let audit_switch = |on| DeviceEvent::AuditChanged {
        setting: AuditSetting::AuditFile,
        on,
    };
    if !old.audit_file && new.audit_file {
        out.push(audit_switch(true));
    }
    match (old.password.is_empty(), new.password.is_empty()) {
        (true, false) => out.push(DeviceEvent::UnattendedChanged(AccessChange::Password(PasswordChange::Set))),
        (false, true) => out.push(DeviceEvent::UnattendedChanged(AccessChange::Password(PasswordChange::Removed))),
        (false, false) if old.password != new.password => {
            out.push(DeviceEvent::UnattendedChanged(AccessChange::Password(PasswordChange::Changed)))
        }
        _ => {}
    }
    if old.approve_mode != new.approve_mode {
        out.push(DeviceEvent::UnattendedChanged(AccessChange::ApproveMode {
            old: old.approve_mode.clone(),
            new: new.approve_mode.clone(),
        }));
    }
    if old.verification_method != new.verification_method {
        out.push(DeviceEvent::UnattendedChanged(AccessChange::VerificationMethod {
            old: old.verification_method.clone(),
            new: new.verification_method.clone(),
        }));
    }
    for (setting, o, n) in [
        (ServerSetting::RendezvousServer, &old.rendezvous, &new.rendezvous),
        (ServerSetting::RelayServer, &old.relay, &new.relay),
        (ServerSetting::ApiServer, &old.api, &new.api),
    ] {
        if o != n {
            out.push(DeviceEvent::ServerChanged {
                setting,
                old: o.clone(),
                new: n.clone(),
            });
        }
    }
    if old.audit_file_names != new.audit_file_names {
        out.push(DeviceEvent::AuditChanged {
            setting: AuditSetting::AuditFileNames,
            on: new.audit_file_names,
        });
    }
    if old.audit_file && !new.audit_file {
        out.push(audit_switch(false));
    }
    out
}

/// Which of `events` (from [`diff`]) are written: none while the file is
/// off before and after; with the switch going off, everything up to and
/// with that line.
pub fn to_write(old_on: bool, new_on: bool, events: Vec<DeviceEvent>) -> Vec<DeviceEvent> {
    if old_on || new_on {
        events
    } else {
        Vec::new()
    }
}

/// Where the watcher keeps the last settings it saw, so a change made
/// while the service was stopped is written at the next start: next to
/// the audit file, in the folder only root or LocalSystem may write.
fn state_path() -> std::path::PathBuf {
    audit::file::dir().join("device-audit.state")
}

fn load_state() -> Option<Settings> {
    let text = std::fs::read_to_string(state_path()).ok()?;
    hbb_common::serde_json::from_str(&text).ok()
}

fn save_state(s: &Settings) {
    let dir = audit::file::dir();
    if !dir.is_dir() {
        // The writer makes and secures the folder with its first line;
        // the state waits until then
        return;
    }
    if let Ok(text) = hbb_common::serde_json::to_string(s) {
        let tmp = dir.join("device-audit.state.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, state_path());
        }
    }
}

/// Watches the device's settings in this process (see [`watcher_here`])
/// and writes what changes. Started once.
pub fn watch_settings() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        std::thread::Builder::new()
            .name("device-audit-settings".to_owned())
            .spawn(|| {
                let mut last = load_state();
                loop {
                    let now = Settings::read();
                    match &last {
                        Some(old) if *old != now => {
                            for e in to_write(old.audit_file, now.audit_file, diff(old, &now)) {
                                // The switch's own line and what came with
                                // it are written whatever the switch says now
                                submit(e);
                            }
                            save_state(&now);
                            last = Some(now);
                        }
                        Some(_) => {}
                        None => {
                            save_state(&now);
                            last = Some(now);
                        }
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
            })
            .map_err(|err| log::error!("device audit: no settings watcher: {err}"))
            .ok();
    });
}

/// Starts what this process does for the audit file: the settings watcher
/// where it belongs. `service_process` is the service (`--service`), not
/// the server process.
pub fn start(service_process: bool) {
    if watcher_here(
        std::env::consts::OS,
        crate::headless::ENABLED,
        service_process,
        crate::platform::is_root(),
    ) {
        watch_settings();
    }
}

/// Hands records to the root service over its IPC (Linux and macOS, a
/// process without rights).
#[derive(Default)]
struct Forward {
    runtime: Option<hbb_common::tokio::runtime::Runtime>,
}

impl audit::Deliver for Forward {
    fn deliver(&mut self, records: &[Record]) -> std::io::Result<usize> {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            if self.runtime.is_none() {
                self.runtime = hbb_common::tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .ok();
            }
            let Some(rt) = &self.runtime else {
                return Err(std::io::Error::new(std::io::ErrorKind::Other, "no runtime"));
            };
            rt.block_on(async {
                let mut conn = crate::ipc::connect_service(1000)
                    .await
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::NotConnected, e.to_string()))?;
                let mut delivered = 0;
                for r in records {
                    let sent = conn
                        .send(&crate::ipc::Data::DeviceAudit(Box::new(r.clone())))
                        .await
                        .is_ok();
                    // The root service answers each one: on macOS it can't
                    // tell who sent a message on a connection already
                    // closed (no peer pid)
                    let taken = sent
                        && matches!(
                            conn.next_timeout(2000).await,
                            Ok(Some(crate::ipc::Data::DeviceAuditTaken(true)))
                        );
                    if !taken {
                        break;
                    }
                    delivered += 1;
                }
                Ok(delivered)
            })
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = records;
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no root service"))
        }
    }
}

/// The root service's side of [`Forward`]: takes a record from the session
/// host when it may be forwarded and the file is on here. True when it was
/// queued.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn take_forwarded(record: Record) -> bool {
    if !may_take(&record, enabled()) {
        return false;
    }
    pipeline().map_or(false, |p| p.submit(record))
}

/// Whether the root service takes a forwarded record: only what happens
/// in a session (never a change of settings or of the switch, never the
/// service's own events), and only while its own switch is on.
pub fn may_take(record: &Record, on: bool) -> bool {
    on && record.event.may_be_forwarded()
}

/// The refusal a login error the device sends tells, or None for what
/// only asks the caller for more (a password, the second factor, to wait
/// for a click).
pub fn refusal_of(message: &str) -> Option<Refusal> {
    use crate::client::{
        LOGIN_MSG_2FA_WRONG, LOGIN_MSG_NO_PASSWORD_ACCESS, LOGIN_MSG_OFFLINE,
        LOGIN_MSG_PASSWORD_EMPTY, LOGIN_MSG_PASSWORD_WRONG, REQUIRE_2FA,
    };
    let r = match message {
        REQUIRE_2FA | LOGIN_MSG_NO_PASSWORD_ACCESS | LOGIN_MSG_PASSWORD_EMPTY => return None,
        LOGIN_MSG_PASSWORD_WRONG => Refusal::WrongPassword,
        LOGIN_MSG_2FA_WRONG => Refusal::SecondFactorFailed,
        LOGIN_MSG_OFFLINE => Refusal::WrongId,
        "Your ip is blocked by the peer" => Refusal::IpNotAllowed,
        "Your ID is blocked by the peer" => Refusal::IdNotAllowed,
        "Please try 1 minute later" => Refusal::TooManyTries,
        "Connection not allowed" => Refusal::BlockedByPolicy,
        crate::onboard::POLICY_PASSWORD_REFUSED => Refusal::BlockedByPolicy,
        "No permission of file transfer"
        | "No permission of viewing camera"
        | "No permission of terminal"
        | "No permission of IP tunneling"
        | "Supported only in the installed version." => Refusal::FeatureDisabled,
        "Someone turns on privacy mode, exit" => Refusal::PrivacyMode,
        "The main window is not open" => Refusal::WindowNotOpen,
        m if m.starts_with("Too many wrong attempts") => Refusal::TooManyTries,
        _ => Refusal::Other,
    };
    Some(r)
}

/// Why a connection that never got in ended, by the reason the connection
/// closed with: the person said no, nobody answered, the caller left.
pub fn refusal_at_close(reason: &str) -> Refusal {
    match reason {
        "connection manager" | "connection manager window closed" => Refusal::UserDenied,
        "Timeout" => Refusal::Timeout,
        "Peer close" | "Reset by the peer" | "End" => Refusal::PeerLeft,
        "stop service" => Refusal::BlockedByPolicy,
        _ => Refusal::Other,
    }
}

/// Why a session ended, by the reason the connection closed with.
pub fn end_reason_of(reason: &str) -> EndReason {
    match reason {
        "Peer close" | "Reset by the peer" | "End" => EndReason::PeerLeft,
        "connection manager" | "connection manager window closed" => EndReason::LocalUser,
        "web console" => EndReason::ServerDisconnect,
        "Timeout" => EndReason::Timeout,
        "auto disconnect" => EndReason::Idle,
        "recording stopped" | "Session scope violation" => EndReason::Policy,
        "stop service" => EndReason::ServiceStopped,
        "switch sides" => EndReason::SwitchSides,
        _ => EndReason::Error,
    }
}

/// What came of an elevation request, by the answer the device sends.
pub fn elevation_of(answer: &str) -> Elevation {
    match answer {
        "" => Elevation::Started,
        "No need to elevate" => Elevation::NotNeeded,
        "No permission" => Elevation::NoPermission,
        _ => Elevation::Failed,
    }
}

/// Count, total size (when every size is known) and the largest file's
/// name of a transfer's files.
pub fn file_summary(files: &[(String, i64)]) -> (u64, Option<u64>, String) {
    let count = files.len() as u64;
    let bytes = files
        .iter()
        .try_fold(0u64, |sum, (_, size)| u64::try_from(*size).ok().map(|s| sum.saturating_add(s)));
    let largest = files
        .iter()
        .max_by_key(|(_, size)| *size)
        .map(|(name, _)| name.clone())
        .unwrap_or_default();
    (count, bytes, largest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hbb_common::audit::{Peer, Route, Session, SessionKind, Via};

    fn s() -> Settings {
        Settings {
            password: fingerprint("stored"),
            approve_mode: "password".into(),
            verification_method: "use-permanent-password".into(),
            rendezvous: "desk.example.com".into(),
            relay: String::new(),
            api: String::new(),
            audit_file: true,
            audit_file_names: false,
        }
    }

    fn types(events: &[DeviceEvent]) -> Vec<String> {
        events
            .iter()
            .map(|e| hbb_common::serde_json::to_string(e).unwrap())
            .collect()
    }

    #[test]
    fn each_process_writes_or_forwards_where_it_may() {
        assert_eq!(mode_for("windows", true, true), Mode::Write);
        // A Windows client that isn't installed has nobody to write for it
        assert_eq!(mode_for("windows", false, false), Mode::Off);
        assert_eq!(mode_for("windows", false, true), Mode::Off);
        assert_eq!(mode_for("linux", true, true), Mode::Write);
        assert_eq!(mode_for("linux", false, true), Mode::Forward);
        assert_eq!(mode_for("macos", false, true), Mode::Forward);
        assert_eq!(mode_for("linux", false, false), Mode::Off);
        assert_eq!(mode_for("macos", false, false), Mode::Off);
    }

    #[test]
    fn the_settings_watcher_runs_where_the_settings_change() {
        // Linux and macOS desktops: the root service
        assert!(watcher_here("linux", false, true, true));
        assert!(!watcher_here("linux", false, false, false));
        assert!(watcher_here("macos", false, true, true));
        assert!(!watcher_here("macos", false, false, false));
        // A root server process on the Linux login screen isn't it
        assert!(!watcher_here("linux", false, false, true));
        // Headless: the root server process, not the service
        assert!(watcher_here("linux", true, false, true));
        assert!(!watcher_here("linux", true, true, true));
        // Windows: the LocalSystem server process
        assert!(watcher_here("windows", false, false, true));
        assert!(!watcher_here("windows", false, true, true));
        assert!(!watcher_here("windows", false, false, false));
    }

    #[test]
    fn the_product_follows_headless_companion_and_incoming_only() {
        assert_eq!(product_of(true, false, false), Product::Headless);
        assert_eq!(product_of(false, true, true), Product::Companion);
        assert_eq!(product_of(false, true, false), Product::Support);
        assert_eq!(product_of(false, false, false), Product::Desktop);
    }

    #[test]
    fn password_changes_are_told_apart_without_the_value() {
        let mut new = s();
        new.password = fingerprint("other");
        assert_eq!(
            diff(&s(), &new),
            vec![DeviceEvent::UnattendedChanged(AccessChange::Password(PasswordChange::Changed))]
        );
        new.password = String::new();
        assert_eq!(
            diff(&s(), &new),
            vec![DeviceEvent::UnattendedChanged(AccessChange::Password(PasswordChange::Removed))]
        );
        assert_eq!(
            diff(&new, &s()),
            vec![DeviceEvent::UnattendedChanged(AccessChange::Password(PasswordChange::Set))]
        );
        // The fingerprint is not the stored form
        assert_ne!(fingerprint("stored"), "stored");
        assert_eq!(fingerprint("stored").len(), 64);
        assert_eq!(fingerprint(""), "");
    }

    #[test]
    fn server_changes_carry_old_and_new() {
        let mut new = s();
        new.rendezvous = "other.example.net".into();
        new.api = "https://other.example.net".into();
        assert_eq!(
            diff(&s(), &new),
            vec![
                DeviceEvent::ServerChanged {
                    setting: ServerSetting::RendezvousServer,
                    old: "desk.example.com".into(),
                    new: "other.example.net".into(),
                },
                DeviceEvent::ServerChanged {
                    setting: ServerSetting::ApiServer,
                    old: String::new(),
                    new: "https://other.example.net".into(),
                },
            ]
        );
        assert!(diff(&s(), &s()).is_empty());
    }

    #[test]
    fn switching_off_is_the_last_line_and_switching_on_the_first() {
        let mut off = s();
        off.audit_file = false;
        off.rendezvous = "other.example.net".into();
        let events = diff(&s(), &off);
        assert_eq!(events.len(), 2);
        assert_eq!(
            events.last().unwrap(),
            &DeviceEvent::AuditChanged {
                setting: AuditSetting::AuditFile,
                on: false
            }
        );
        // Written although the switch is off now
        assert_eq!(to_write(true, false, events.clone()), events);
        let on = diff(&off, &s());
        assert_eq!(
            on.first().unwrap(),
            &DeviceEvent::AuditChanged {
                setting: AuditSetting::AuditFile,
                on: true
            }
        );
        // Changes while it stays off are not written
        let mut off2 = off.clone();
        off2.rendezvous = "third.example.org".into();
        assert!(to_write(false, false, diff(&off, &off2)).is_empty());
        assert_eq!(types(&to_write(false, true, on.clone())), types(&on));
    }

    #[test]
    fn the_root_service_takes_only_session_events_while_on() {
        let session = Session {
            id: "1".into(),
            reference: String::new(),
            kind: Some(SessionKind::Remote),
            peer: Peer::default(),
            via: Via {
                route: Route::Direct,
                rendezvous: String::new(),
                relay: String::new(),
            },
        };
        let refused = Record::now(DeviceEvent::SessionRefused {
            session,
            reason: audit::Refusal::WrongPassword,
        });
        assert!(may_take(&refused, true));
        assert!(!may_take(&refused, false));
        for forged in [
            DeviceEvent::AuditChanged {
                setting: AuditSetting::AuditFile,
                on: false,
            },
            DeviceEvent::ServiceStopped,
            DeviceEvent::ServerChanged {
                setting: ServerSetting::RendezvousServer,
                old: String::new(),
                new: "evil.example".into(),
            },
            DeviceEvent::UnattendedChanged(AccessChange::Password(PasswordChange::Removed)),
        ] {
            assert!(!may_take(&Record::now(forged), true));
        }
    }

    #[test]
    fn login_errors_name_their_refusal_and_prompts_none() {
        use crate::client::*;
        assert_eq!(refusal_of(LOGIN_MSG_PASSWORD_WRONG), Some(Refusal::WrongPassword));
        assert_eq!(refusal_of(LOGIN_MSG_2FA_WRONG), Some(Refusal::SecondFactorFailed));
        assert_eq!(refusal_of("Too many wrong attempts"), Some(Refusal::TooManyTries));
        assert_eq!(
            refusal_of("Too many wrong attempts for IPv6 prefix /64"),
            Some(Refusal::TooManyTries)
        );
        assert_eq!(refusal_of("Please try 1 minute later"), Some(Refusal::TooManyTries));
        assert_eq!(refusal_of("Your ip is blocked by the peer"), Some(Refusal::IpNotAllowed));
        assert_eq!(refusal_of("Your ID is blocked by the peer"), Some(Refusal::IdNotAllowed));
        assert_eq!(
            refusal_of(crate::onboard::POLICY_PASSWORD_REFUSED),
            Some(Refusal::BlockedByPolicy)
        );
        assert_eq!(refusal_of("No permission of terminal"), Some(Refusal::FeatureDisabled));
        assert_eq!(refusal_of(LOGIN_MSG_OFFLINE), Some(Refusal::WrongId));
        assert_eq!(refusal_of("something new"), Some(Refusal::Other));
        // Prompts are no refusal: the caller is asked for more
        assert_eq!(refusal_of(REQUIRE_2FA), None);
        assert_eq!(refusal_of(LOGIN_MSG_NO_PASSWORD_ACCESS), None);
        assert_eq!(refusal_of(LOGIN_MSG_PASSWORD_EMPTY), None);
    }

    #[test]
    fn close_reasons_map_to_end_and_refusal_reasons() {
        assert_eq!(end_reason_of("Peer close"), EndReason::PeerLeft);
        assert_eq!(end_reason_of("connection manager"), EndReason::LocalUser);
        assert_eq!(end_reason_of("web console"), EndReason::ServerDisconnect);
        assert_eq!(end_reason_of("Timeout"), EndReason::Timeout);
        assert_eq!(end_reason_of("auto disconnect"), EndReason::Idle);
        assert_eq!(end_reason_of("recording stopped"), EndReason::Policy);
        assert_eq!(end_reason_of("Session scope violation"), EndReason::Policy);
        assert_eq!(end_reason_of("stop service"), EndReason::ServiceStopped);
        assert_eq!(end_reason_of("switch sides"), EndReason::SwitchSides);
        assert_eq!(end_reason_of("Connection reset by peer (os error 104)"), EndReason::Error);
        assert_eq!(refusal_at_close("connection manager"), Refusal::UserDenied);
        assert_eq!(refusal_at_close("Timeout"), Refusal::Timeout);
        assert_eq!(refusal_at_close("Reset by the peer"), Refusal::PeerLeft);
    }

    #[test]
    fn elevation_answers_and_file_summaries() {
        assert_eq!(elevation_of(""), Elevation::Started);
        assert_eq!(elevation_of("No need to elevate"), Elevation::NotNeeded);
        assert_eq!(elevation_of("No permission"), Elevation::NoPermission);
        assert_eq!(elevation_of("Access is denied. (os error 5)"), Elevation::Failed);
        let files = vec![("a.txt".to_owned(), 10), ("big.iso".to_owned(), 4000), ("c".to_owned(), 0)];
        assert_eq!(file_summary(&files), (3, Some(4010), "big.iso".to_owned()));
        // A size the device doesn't know: no total
        let files = vec![("a".to_owned(), 10), ("b".to_owned(), -1)];
        assert_eq!(file_summary(&files).1, None);
        assert_eq!(file_summary(&[]), (0, Some(0), String::new()));
    }
}
