//! The Wazuh agent on this computer: where its files are, what it says
//! about itself, and the steps of `ensure` that touch the system. Paths
//! and file layouts were measured on 4.10.5 and 4.14.11 packages
//! (docs/wazuh-agent-job.md).

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use sha2::{Digest, Sha512};

use super::{
    job::{Manager, Package, MAX_PACKAGE},
    text::{self, Version},
};
use crate::fleet::process;

/// The agent's files.
pub struct Paths {
    pub dir: PathBuf,
    pub conf: PathBuf,
    pub keys: PathBuf,
    pub state: PathBuf,
}

#[cfg(windows)]
pub fn paths() -> Paths {
    // The MSI is a 32-bit package: it installs into the 32-bit Program
    // Files folder
    let base = std::env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Program Files (x86)"));
    let dir = base.join("ossec-agent");
    Paths {
        conf: dir.join("ossec.conf"),
        keys: dir.join("client.keys"),
        state: dir.join("wazuh-agent.state"),
        dir,
    }
}

#[cfg(not(windows))]
pub fn paths() -> Paths {
    let dir = PathBuf::from("/var/ossec");
    Paths {
        conf: dir.join("etc/ossec.conf"),
        keys: dir.join("etc/client.keys"),
        state: dir.join("var/run/wazuh-agentd.state"),
        dir,
    }
}

/// The system as the package list names it.
pub fn os() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        std::env::consts::OS
    }
}

pub fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" | "x86" => "x86_64",
        "aarch64" => "aarch64",
        other => other,
    }
}

/// The package format of this computer: msi, deb where dpkg keeps the
/// packages, else rpm.
pub fn package_format() -> Option<&'static str> {
    if cfg!(windows) {
        return Some("msi");
    }
    if Path::new("/var/lib/dpkg/status").is_file() && which("dpkg") {
        Some("deb")
    } else if which("rpm") {
        Some("rpm")
    } else {
        None
    }
}

fn which(program: &str) -> bool {
    ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]
        .iter()
        .any(|dir| Path::new(dir).join(program).is_file())
}

/// A file of up to `max` bytes as text; None when it can't be read.
fn read_small(path: &Path, max: u64) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(max).read_to_end(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

/// Whether the agent's program is there. A Wazuh manager has the same
/// folder: it counts as no agent.
pub fn installed(p: &Paths) -> bool {
    if cfg!(windows) {
        p.dir.join("wazuh-agent.exe").is_file()
    } else {
        p.dir.join("bin/wazuh-agentd").exists() && !p.dir.join("bin/wazuh-analysisd").exists()
    }
}

/// Whether a Wazuh manager is installed here.
pub fn is_manager(p: &Paths) -> bool {
    !cfg!(windows) && p.dir.join("bin/wazuh-analysisd").exists()
}

pub fn version(p: &Paths) -> Option<Version> {
    if let Some(v) =
        read_small(&p.dir.join("VERSION.json"), 4096).and_then(|t| text::version_of_json(&t))
    {
        return Some(v);
    }
    if cfg!(windows) {
        read_small(&p.dir.join("VERSION"), 256).and_then(|t| text::version_of_file(&t))
    } else {
        read_small(&p.dir.join("bin/wazuh-control"), 2048)
            .and_then(|t| text::version_of_control(&t))
    }
}

/// The agent id of `client.keys`: its first field, read alone.
pub fn agent_id(p: &Paths) -> Result<Option<String>, ()> {
    match std::fs::File::open(&p.keys) {
        Ok(file) => Ok(text::agent_id_from(file)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Running,
    Stopped,
    Missing,
    Unknown,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Service::Running => "running",
            Service::Stopped => "stopped",
            Service::Missing => "missing",
            Service::Unknown => "unknown",
        }
    }
}

#[cfg(windows)]
const SERVICE: &str = "WazuhSvc";
#[cfg(not(windows))]
const SERVICE: &str = "wazuh-agent";

fn systemd() -> bool {
    Path::new("/run/systemd/system").is_dir() && which("systemctl")
}

pub fn service(p: &Paths) -> Service {
    if cfg!(windows) {
        let mut command = Command::new("sc.exe");
        command.args(["query", SERVICE]);
        return match process::run(command, Duration::from_secs(20)) {
            Ok(out) if out.output.contains("RUNNING") => Service::Running,
            Ok(out) if out.exit_code == Some(1060) || out.output.contains("1060") => {
                Service::Missing
            }
            Ok(out) if out.exit_code == Some(0) => Service::Stopped,
            _ => Service::Unknown,
        };
    }
    if !installed(p) {
        return Service::Missing;
    }
    if systemd() {
        let mut command = Command::new("systemctl");
        command.args(["is-active", SERVICE]);
        if let Ok(out) = process::run(command, Duration::from_secs(20)) {
            return if out.output.trim() == "active" {
                Service::Running
            } else {
                Service::Stopped
            };
        }
    }
    // Without systemd: the agent daemon's pid file
    match std::fs::read_dir(p.dir.join("var/run")) {
        Ok(entries) => {
            let running = entries.flatten().any(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                name.starts_with("wazuh-agentd-") && name.ends_with(".pid")
            });
            if running {
                Service::Running
            } else {
                Service::Stopped
            }
        }
        Err(_) => Service::Unknown,
    }
}

/// The agent's own times are local times: RFC 3339 in UTC for the
/// server.
fn utc(local: &str) -> String {
    use chrono::{Local, NaiveDateTime, TimeZone};
    NaiveDateTime::parse_from_str(local, "%Y-%m-%d %H:%M:%S")
        .ok()
        .and_then(|t| Local.from_local_datetime(&t).single())
        .map(|t| {
            t.with_timezone(&chrono::Utc)
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        })
        .unwrap_or_default()
}

/// The report of docs/wazuh-agent-job.md.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub supported: bool,
    pub readable: bool,
    pub installed: bool,
    pub managed: bool,
    pub version: Option<Version>,
    pub agent_id: String,
    pub manager: String,
    pub service: String,
    pub state: String,
    pub last_keepalive: String,
    pub last_ack: String,
    pub error: String,
}

impl Report {
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "v": 1,
            "supported": self.supported,
            "readable": self.readable,
            "installed": self.installed,
            "managed": self.managed,
            "version": self.version.map(|v| v.to_string()).unwrap_or_default(),
            "agent_id": self.agent_id,
            "manager": self.manager,
            "service": self.service,
            "state": self.state,
            "last_keepalive": self.last_keepalive,
            "last_ack": self.last_ack,
            "error": self.error,
        })
    }
}

pub fn read_report(p: &Paths) -> Report {
    let mut report = Report {
        supported: cfg!(any(windows, target_os = "linux")),
        ..Default::default()
    };
    if !report.supported {
        report.state = "unsupported".to_owned();
        return report;
    }
    report.installed = installed(p);
    if !report.installed && p.dir.is_dir() && std::fs::read_dir(&p.dir).is_err() {
        // The agent's folder is there but closed to this process (a
        // Desktop without full rights on Linux): it can't tell more
        report.installed = true;
        report.state = "unknown".to_owned();
        report.service = Service::Unknown.name().to_owned();
        report.error = "not_readable".to_owned();
        return report;
    }
    let service = if report.installed {
        service(p)
    } else {
        Service::Missing
    };
    report.service = service.name().to_owned();
    if !report.installed {
        report.readable = true;
        report.state = "not_installed".to_owned();
        return report;
    }
    let conf = read_small(&p.conf, 1024 * 1024);
    report.readable = conf.is_some();
    if let Some(conf) = &conf {
        report.managed = matches!(text::find_block(conf), Ok(Some(_)));
        report.manager = text::manager_of(conf).unwrap_or_default();
    } else {
        report.error = "not_readable".to_owned();
    }
    report.version = version(p);
    match agent_id(p) {
        Ok(id) => report.agent_id = id.unwrap_or_default(),
        Err(()) if report.error.is_empty() => report.error = "keys_unreadable".to_owned(),
        Err(()) => {}
    }
    let state = read_small(&p.state, 16 * 1024).map(|t| text::parse_state(&t));
    report.state = match (service, &state) {
        (Service::Stopped, _) => "stopped".to_owned(),
        (_, Some(s)) if !s.status.is_empty() => s.status.clone(),
        _ => "unknown".to_owned(),
    };
    if let Some(s) = state {
        report.last_keepalive = utc(&s.last_keepalive);
        report.last_ack = utc(&s.last_ack);
    } else if report.error.is_empty() && service == Service::Running {
        report.error = "state_unreadable".to_owned();
    }
    report
}

/// What went wrong in a step: the result's code and a sentence.
#[derive(Debug)]
pub struct Failed {
    pub code: &'static str,
    pub message: String,
}

pub fn failed(code: &'static str, message: impl Into<String>) -> Failed {
    Failed {
        code,
        message: message.into(),
    }
}

/// The folder downloads go to: made by us with its final rights in a
/// parent only administrators can write, like the device audit folder.
fn download_dir() -> PathBuf {
    #[cfg(windows)]
    {
        return hbb_common::audit::file::dir()
            .parent()
            .map(|p| p.join("NeoDesk Wazuh"))
            .unwrap_or_else(|| PathBuf::from("C:\\Program Files\\NeoDesk Wazuh"));
    }
    #[allow(unreachable_code)]
    PathBuf::from("/var/lib/neodesk-wazuh")
}

/// A downloaded package, removed when dropped.
pub struct Download {
    pub path: PathBuf,
    _folder: hbb_common::audit::Folder,
}

impl Drop for Download {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Downloads `package` within `budget`, hashing as it writes, and keeps
/// the file only when its SHA-512 is the package's.
pub fn download(package: &Package, budget: Duration) -> Result<Download, Failed> {
    let folder = hbb_common::audit::Folder::open_or_create(&download_dir()).map_err(|err| {
        let reason =
            hbb_common::audit::file::unavailable_reason(&err).unwrap_or_else(|| err.to_string());
        failed(
            "download_failed",
            format!("The download folder can't be used ({reason})."),
        )
    })?;
    let name = format!(
        "wazuh-agent-{}.{}",
        uuid::Uuid::new_v4().simple(),
        package.format
    );
    let path = folder.path().join(name);
    let download = Download {
        path: path.clone(),
        _folder: folder,
    };
    let limit = package.size.unwrap_or(MAX_PACKAGE).min(MAX_PACKAGE);
    let client =
        crate::hbbs_http::create_http_client_with_url_strict(&package.url).map_err(|err| {
            failed(
                "download_failed",
                format!("The download can't start: {err}"),
            )
        })?;
    let mut response = client
        .get(&package.url)
        .timeout(budget)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|err| failed("download_failed", format!("The download failed: {err}")))?;
    if response.url().scheme() != "https" {
        return Err(failed(
            "download_failed",
            "The download was redirected away from https.",
        ));
    }
    if response.content_length().map_or(false, |len| len > limit) {
        return Err(failed(
            "download_too_large",
            format!("The package is larger than {limit} bytes."),
        ));
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(hbb_common::libc::O_NOFOLLOW);
    }
    let mut file = options.open(&path).map_err(|err| {
        failed(
            "download_failed",
            format!("The package can't be written: {err}"),
        )
    })?;
    let started = Instant::now();
    let mut hash = Sha512::new();
    let mut written: u64 = 0;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if started.elapsed() > budget {
            return Err(failed("download_failed", "The download took too long."));
        }
        let n = response
            .read(&mut buf)
            .map_err(|err| failed("download_failed", format!("The download failed: {err}")))?;
        if n == 0 {
            break;
        }
        written += n as u64;
        if written > limit {
            return Err(failed(
                "download_too_large",
                format!("The package is larger than {limit} bytes."),
            ));
        }
        hash.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|err| {
            failed(
                "download_failed",
                format!("The package can't be written: {err}"),
            )
        })?;
    }
    file.sync_all().map_err(|err| {
        failed(
            "download_failed",
            format!("The package can't be written: {err}"),
        )
    })?;
    drop(file);
    let got = hex(&hash.finalize());
    if !hash_matches(&got, &package.sha512) {
        return Err(failed(
            "hash_mismatch",
            format!("The package's SHA-512 is not the one the server named ({written} bytes). Nothing was installed."),
        ));
    }
    Ok(download)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The hash check: equal in every digit.
pub fn hash_matches(got: &str, want: &str) -> bool {
    got.len() == 128 && got.eq_ignore_ascii_case(want)
}

/// SHA-512 of a file, as the download computes it.
#[cfg(test)]
pub fn sha512_of(path: &Path) -> String {
    let mut hash = Sha512::new();
    hash.update(std::fs::read(path).unwrap());
    hex(&hash.finalize())
}

/// Installs the package. A fresh install tells Wazuh's installer the
/// manager, so its stock block doesn't keep the placeholder.
pub fn install(
    file: &Path,
    package: &Package,
    manager: &Manager,
    fresh: bool,
    budget: Duration,
) -> Result<(), Failed> {
    let port = manager.port.to_string();
    let mut command = match package.format.as_str() {
        "msi" => {
            let mut c = Command::new("msiexec.exe");
            c.arg("/i").arg(file).args(["/qn", "/norestart"]);
            if fresh {
                c.arg(format!("WAZUH_MANAGER={}", manager.address));
                c.arg(format!("WAZUH_MANAGER_PORT={port}"));
            }
            c
        }
        "deb" => {
            let mut c = if which("apt-get") {
                let mut c = Command::new("apt-get");
                c.args(["install", "-y", "--no-install-recommends"]);
                c
            } else {
                let mut c = Command::new("dpkg");
                c.arg("-i");
                c
            };
            c.arg(file);
            c.env("DEBIAN_FRONTEND", "noninteractive");
            c
        }
        _ => {
            let mut c = if which("dnf") {
                let mut c = Command::new("dnf");
                c.args(["install", "-y"]);
                c
            } else if which("yum") {
                let mut c = Command::new("yum");
                c.args(["install", "-y"]);
                c
            } else {
                let mut c = Command::new("rpm");
                c.arg("-Uvh");
                c
            };
            c.arg(file);
            c
        }
    };
    if fresh && package.format != "msi" {
        command.env("WAZUH_MANAGER", &manager.address);
        command.env("WAZUH_MANAGER_PORT", &port);
    }
    let outcome = process::run(command, budget).map_err(|err| {
        failed(
            "install_failed",
            format!("The installer could not start: {err}"),
        )
    })?;
    if outcome.timed_out {
        return Err(failed(
            "install_failed",
            "The installer did not finish in time.",
        ));
    }
    // 3010: Windows Installer asks for a restart, the agent runs anyway
    match outcome.exit_code {
        Some(0) | Some(3010) => Ok(()),
        code => Err(failed(
            "install_failed",
            format!(
                "The installer failed ({code:?}): {}",
                text::cut(outcome.output.trim(), 2000)
            ),
        )),
    }
}

/// Replaces `path` with `bytes`: written to a new file next to it and
/// moved over it, so a reader never sees half a file. The file keeps the
/// owner, group and mode the agent's installer gave it (Windows: its
/// security descriptor). A file that is missing gets `fallback_mode`, owner
/// root and the group `wazuh` on Linux.
pub fn replace_file(path: &Path, bytes: &[u8], fallback_mode: u32) -> std::io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("no folder"))?;
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("no file name"))?;
    let tmp = dir.join(format!(
        ".{}.neodesk-{}",
        name.to_string_lossy(),
        uuid::Uuid::new_v4().simple()
    ));
    let result = write_new(&tmp, path, bytes, fallback_mode).and_then(|_| swap(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(unix)]
fn write_new(tmp: &Path, path: &Path, bytes: &[u8], fallback_mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    use std::os::unix::io::AsRawFd;
    let (uid, gid, mode) = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => (meta.uid(), meta.gid(), meta.mode() & 0o7777),
        Ok(_) => return Err(std::io::Error::other("not a regular file")),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            (0, wazuh_gid().unwrap_or(0), fallback_mode)
        }
        Err(err) => return Err(err),
    };
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(hbb_common::libc::O_NOFOLLOW)
        .open(tmp)?;
    file.write_all(bytes)?;
    let fd = file.as_raw_fd();
    unsafe {
        if hbb_common::libc::fchown(fd, uid, gid) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        if hbb_common::libc::fchmod(fd, mode as hbb_common::libc::mode_t) != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    file.sync_all()
}

#[cfg(unix)]
fn swap(tmp: &Path, path: &Path) -> std::io::Result<()> {
    std::fs::rename(tmp, path)?;
    if let Some(dir) = path.parent() {
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

#[cfg(unix)]
fn wazuh_gid() -> Option<u32> {
    let name = std::ffi::CString::new("wazuh").ok()?;
    let group = unsafe { hbb_common::libc::getgrnam(name.as_ptr()) };
    if group.is_null() {
        None
    } else {
        Some(unsafe { (*group).gr_gid })
    }
}

#[cfg(windows)]
fn write_new(tmp: &Path, _path: &Path, bytes: &[u8], _fallback_mode: u32) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// ReplaceFileW keeps the replaced file's security descriptor and
/// attributes; a file that isn't there yet takes the folder's.
#[cfg(windows)]
fn swap(tmp: &Path, path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::PCWSTR,
        Win32::Storage::FileSystem::{ReplaceFileW, REPLACE_FILE_FLAGS},
    };
    if !path.exists() {
        return std::fs::rename(tmp, path);
    }
    let wide = |p: &Path| {
        p.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let (target, source) = (wide(path), wide(tmp));
    unsafe {
        ReplaceFileW(
            PCWSTR(target.as_ptr()),
            PCWSTR(source.as_ptr()),
            PCWSTR::null(),
            REPLACE_FILE_FLAGS(0),
            None,
            None,
        )
    }
    .map_err(|err| std::io::Error::other(err.to_string()))
}

/// Starts the agent, or restarts it when `restart` is set.
pub fn start(restart: bool) -> Result<(), Failed> {
    let run = |program: &str, args: &[&str]| -> Result<String, String> {
        process::quick(program, args, Duration::from_secs(90))
    };
    let result = if cfg!(windows) {
        if restart {
            let _ = run("net.exe", &["stop", SERVICE]);
        }
        let _ = run("sc.exe", &["config", SERVICE, "start=", "auto"]);
        match run("net.exe", &["start", SERVICE]) {
            // 2182: the service runs already
            Err(out) if out.contains("2182") || out.contains("already been started") => {
                Ok(String::new())
            }
            other => other,
        }
    } else if systemd() {
        let _ = run("systemctl", &["daemon-reload"]);
        let _ = run("systemctl", &["enable", SERVICE]);
        run(
            "systemctl",
            &[if restart { "restart" } else { "start" }, SERVICE],
        )
    } else {
        run(
            "/var/ossec/bin/wazuh-control",
            &[if restart { "restart" } else { "start" }],
        )
    };
    result.map(|_| ()).map_err(|out| {
        failed(
            "service_failed",
            format!(
                "The Wazuh agent's service did not start: {}",
                text::cut(out.trim(), 1000)
            ),
        )
    })
}

/// Waits until the state file says connected, at most `wait`.
pub fn wait_connected(p: &Paths, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    loop {
        if read_small(&p.state, 16 * 1024).map(|t| text::parse_state(&t).status == "connected")
            == Some(true)
        {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_check_needs_every_digit() {
        let want = "ab".repeat(64);
        assert!(hash_matches(&want, &want));
        assert!(hash_matches(&want.to_ascii_uppercase(), &want));
        let mut other = want.clone();
        other.replace_range(127..128, "c");
        assert!(!hash_matches(&other, &want));
        assert!(!hash_matches("", ""));
        assert!(!hash_matches(&want[..64], &want[..64]));
    }

    #[test]
    fn sha512_of_known_bytes() {
        let dir = std::env::temp_dir().join(format!(
            "neodesk-wazuh-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("abc");
        std::fs::write(&file, b"abc").unwrap();
        // FIPS 180-2's example for "abc"
        assert_eq!(
            sha512_of(&file),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A Desktop without full rights on Linux sees the agent's folder but
    /// not into it: the report says so instead of "not installed".
    #[cfg(unix)]
    #[test]
    fn a_closed_agent_folder_is_reported_as_not_readable() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { hbb_common::libc::geteuid() } == 0 {
            return; // root reads every folder
        }
        let dir = std::env::temp_dir().join(format!(
            "neodesk-wazuh-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(dir.join("bin/wazuh-agentd"), b"").unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
        let p = Paths {
            conf: dir.join("etc/ossec.conf"),
            keys: dir.join("etc/client.keys"),
            state: dir.join("var/run/wazuh-agentd.state"),
            dir: dir.clone(),
        };
        let report = read_report(&p);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(report.installed && !report.readable, "{report:?}");
        assert_eq!(report.error, "not_readable");
        assert_eq!(report.state, "unknown");
    }

    #[cfg(unix)]
    #[test]
    fn a_replaced_file_keeps_its_mode_and_nothing_else_is_left() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "neodesk-wazuh-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ossec.conf");
        std::fs::write(&file, b"old").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o660)).unwrap();
        replace_file(&file, b"new", 0o640).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o7777,
            0o660
        );
        // A link in place of the file is not followed
        let target = dir.join("elsewhere");
        std::fs::write(&target, b"keep").unwrap();
        let link = dir.join("client.keys");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(replace_file(&link, b"x", 0o640).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains("neodesk-"))
            .collect();
        assert!(left.is_empty(), "temporary files left: {left:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
