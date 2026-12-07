//! The `wazuh_agent` fleet task: install, enrol and report the Wazuh
//! agent on this computer. The wire format, what each step does and what
//! the report can and can't prove are in docs/wazuh-agent-job.md.
//!
//! The enrolment key arrives in the sealed heartbeat answer, lives in the
//! [`job::Enrolment`] of the running task (wiped when it is dropped) and
//! goes nowhere but `client.keys`: no log line, result, error text or
//! snapshot holds it. What leaves the client of `client.keys` is the
//! agent id and the key's fingerprint.
//!
//! This version runs on Linux only (W70). The Windows code stays in the
//! tree and compiles, but no Windows client announces the capability or
//! runs the job.

mod agent;
#[cfg(unix)]
mod files;
pub mod job;
pub mod text;

use std::time::{Duration, SystemTime};

use hbb_common::log;
use serde_json::{json, Value};

pub use job::{Action, Job};

use agent::{Agent, Deadline, Keys};

/// The capability the client lists in its identity.
pub const CAPABILITY: &str = "wazuh_agent_v1";

/// How long ensure waits for the agent to connect.
const CONNECT_WAIT: Duration = Duration::from_secs(90);
/// What a job keeps of its time for the report at its end.
const REPORT_RESERVE: Duration = Duration::from_secs(10);
/// NeoDesk's own state, in the folder downloads go to.
const STATE_FILE: &str = "managed.json";

/// Whether a client on `os` with these rights lists the capability: only
/// a Linux client running as root.
pub fn announced(os: &str, elevated: bool) -> bool {
    os == "linux" && elevated
}

/// Whether this client lists the capability.
pub fn capable() -> bool {
    announced(std::env::consts::OS, super::host::can_run_admin_tasks())
}

/// Why ensure doesn't run on `os` with these rights; None when it does.
fn refusal(os: &str, elevated: bool) -> Option<Outcome> {
    if os != "linux" {
        return Some((
            "unsupported",
            "unsupported_os",
            "This version installs the Wazuh agent on Linux only.".to_owned(),
        ));
    }
    if !elevated {
        return Some((
            "permission_denied",
            "not_elevated",
            "This device can't run tasks that need administrator rights.".to_owned(),
        ));
    }
    None
}

/// NeoDesk's record of the agent it manages (docs/wazuh-agent-job.md,
/// "NeoDesk's own state"). Empty agent id and fingerprint: NeoDesk
/// installed the agent and hasn't enrolled it yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Managed {
    pub connection: String,
    pub agent_id: String,
    pub key_fp: String,
}

impl Managed {
    pub fn parse(bytes: &[u8]) -> Option<Managed> {
        let v: Value = serde_json::from_slice(bytes).ok()?;
        if v.get("v").and_then(Value::as_i64) != Some(1) {
            return None;
        }
        let field = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        let m = Managed {
            connection: field("connection")?,
            agent_id: field("agent_id")?,
            key_fp: field("key_fp")?,
        };
        let token = |t: &str| {
            (1..=64).contains(&t.len())
                && t.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        };
        let enrolled = text::is_agent_id(&m.agent_id) && text::is_fingerprint(&m.key_fp);
        let fresh = m.agent_id.is_empty() && m.key_fp.is_empty();
        (token(&m.connection) && (enrolled || fresh)).then_some(m)
    }

    pub fn json(&self) -> Vec<u8> {
        json!({"v": 1, "connection": self.connection, "agent_id": self.agent_id, "key_fp": self.key_fp})
            .to_string()
            .into_bytes()
    }

    /// Whether `client.keys` holds what this record names.
    pub fn matches(&self, keys: &Keys) -> bool {
        self.agent_id == keys.agent_id.as_deref().unwrap_or("")
            && self.key_fp == keys.key_fp.as_deref().unwrap_or("")
    }
}

/// Where NeoDesk's state is kept.
trait StateStore {
    fn read(&self) -> Result<Option<Managed>, String>;
    fn write(&self, state: Option<&Managed>) -> Result<(), String>;
}

/// The state file in NeoDesk's own folder, opened as the device audit
/// folder is: parent chain checked, root only.
struct StateFolder;

impl StateFolder {
    fn folder() -> Result<hbb_common::audit::Folder, String> {
        hbb_common::audit::Folder::open_or_create(&agent::download_dir()).map_err(|err| {
            hbb_common::audit::file::unavailable_reason(&err).unwrap_or_else(|| err.to_string())
        })
    }
}

impl StateStore for StateFolder {
    fn read(&self) -> Result<Option<Managed>, String> {
        let bytes = Self::folder()?
            .read_state(STATE_FILE)
            .map_err(|err| err.to_string())?;
        // A file that doesn't parse is no record: nothing is NeoDesk's
        Ok(bytes.and_then(|b| Managed::parse(&b)))
    }

    fn write(&self, state: Option<&Managed>) -> Result<(), String> {
        let folder = Self::folder()?;
        match state {
            Some(m) => folder.write_state_mode(
                STATE_FILE,
                &m.json(),
                hbb_common::audit::StateMode::Private,
            ),
            None => folder.remove_state(STATE_FILE),
        }
        .map_err(|err| err.to_string())
    }
}

/// Whether ensure may change the agent that is here, by NeoDesk's own
/// state: only an agent NeoDesk installed or enrolled for this connection,
/// still with the agent id and key NeoDesk wrote, unless the job takes it
/// over.
fn ownership(
    state: Option<&Managed>,
    keys: &Keys,
    connection: &str,
    take_over: bool,
) -> Result<(), Outcome> {
    if take_over {
        return Ok(());
    }
    match state {
        None => Err((
            "error",
            "agent_not_managed",
            "A Wazuh agent that NeoDesk didn't install is already here. NeoDesk left it as it is."
                .to_owned(),
        )),
        Some(m) if m.connection != connection || !m.matches(keys) => Err((
            "error",
            "agent_managed_elsewhere",
            "The Wazuh agent here is enrolled with another connection or registration. NeoDesk left it as it is."
                .to_owned(),
        )),
        Some(_) => Ok(()),
    }
}

/// The agent's report now (docs/wazuh-agent-job.md, "The report").
pub fn report() -> Value {
    report_within(Deadline::after(Duration::from_secs(60)))
}

fn report_within(deadline: Deadline) -> Value {
    let paths = agent::paths();
    // NeoDesk's state is root's: read only where the agent is there
    let managed = if cfg!(target_os = "linux") && agent::installed(&paths) {
        StateFolder.read().ok().flatten()
    } else {
        None
    };
    agent::read_report(&paths, managed.as_ref(), deadline).json()
}

/// The report as a telemetry snapshot.
pub fn snapshot() -> Value {
    snapshot_of(report())
}

fn snapshot_of(report: Value) -> Value {
    json!({
        "kind": "wazuh_agent",
        "sample_id": uuid::Uuid::new_v4().to_string(),
        "status": "ok",
        "collected_at": crate::fleet::now_rfc3339(),
        "data": report,
    })
}

/// What ensure changed, in the order it happened.
#[derive(Default)]
struct Changes(Vec<&'static str>);

impl Changes {
    fn add(&mut self, what: &'static str) {
        if !self.0.contains(&what) {
            self.0.push(what);
        }
    }
}

/// The final status, the code and a sentence for the console.
type Outcome = (&'static str, &'static str, String);

/// Carries out the job and gives the status and the result of the run.
pub fn execute(run_id: i64, job: &Job, timeout: Duration, elevated: bool) -> (String, Value) {
    let started_at = crate::fleet::now_rfc3339();
    let deadline = Deadline::after(timeout);
    let mut changes = Changes::default();
    let (status, code, output) = match job.action {
        Action::Report => ("ok", "", "The Wazuh agent was read.".to_owned()),
        Action::Ensure => ensure(job, deadline, elevated, &mut changes, &StateFolder),
    };
    let report = report_within(Deadline::after(deadline.left().max(Duration::from_secs(1))));
    log::info!(
        "wazuh agent job {run_id}: {status} {code} changes={:?}",
        changes.0
    );
    let mut result = json!({
        "run_id": run_id,
        "exit_code": Value::Null,
        "output": output,
        "started_at": started_at,
        "finished_at": crate::fleet::now_rfc3339(),
        "changes": changes.0,
        "wazuh_agent": report.clone(),
        "snapshot": snapshot_of(report),
    });
    if !code.is_empty() {
        result["code"] = json!(code);
    }
    (status.to_owned(), result)
}

fn folder_failed(err: &std::io::Error, what: &str) -> Outcome {
    let code = agent::folder_code(err);
    let message = if code == "agent_folder_unsafe" {
        format!(
            "The agent's folder holds something NeoDesk doesn't use ({what}). Nothing was changed."
        )
    } else {
        format!("{what} can't be read.")
    };
    ("error", code, message)
}

fn ensure(
    job: &Job,
    job_deadline: Deadline,
    elevated: bool,
    changes: &mut Changes,
    store: &dyn StateStore,
) -> Outcome {
    let job_started = SystemTime::now();
    if let Some(refused) = refusal(agent::os(), elevated) {
        return refused;
    }
    let deadline = job_deadline.minus(REPORT_RESERVE);
    let Some(manager) = job.manager.as_ref() else {
        return (
            "error",
            "invalid_job",
            "The job names no manager.".to_owned(),
        );
    };
    let Some(enrolment) = job.enrolment.as_ref() else {
        return (
            "error",
            "enrolment_missing",
            "The job brought no enrolment.".to_owned(),
        );
    };
    let paths = agent::paths();
    if agent::is_manager(&paths) {
        return (
            "error",
            "agent_not_managed",
            "A Wazuh manager is installed on this computer; NeoDesk leaves it alone.".to_owned(),
        );
    }
    let state = match store.read() {
        Ok(state) => state,
        Err(why) => {
            return (
                "error",
                "config_failed",
                format!("NeoDesk's own state can't be read ({why})."),
            )
        }
    };
    let installed_before = agent::installed(&paths);
    let mut installed_version = None;
    if installed_before {
        let agent = match Agent::open(&paths) {
            Ok(Some(agent)) => agent,
            Ok(None) => {
                return (
                    "error",
                    "agent_folder_unsafe",
                    "The agent's folder can't be opened.".to_owned(),
                )
            }
            Err(err) => return folder_failed(&err, "the agent's folder"),
        };
        let keys = match agent.keys() {
            Ok(keys) => keys,
            Err(err) => return folder_failed(&err, "client.keys"),
        };
        if let Err(refused) = ownership(state.as_ref(), &keys, &job.connection, job.take_over) {
            return refused;
        }
        match installed_version_of(&agent, manager.version) {
            Ok(version) => installed_version = Some(version),
            Err(refused) => return refused,
        }
    }
    let Some(format) = agent::package_format() else {
        return (
            "error",
            "no_package",
            "This computer has neither dpkg nor rpm.".to_owned(),
        );
    };
    let Some(package) = job::pick(&job.packages, agent::os(), agent::arch(), format) else {
        return (
            "error",
            "no_package",
            format!(
                "The job has no package for {} {} ({format}).",
                agent::os(),
                agent::arch()
            ),
        );
    };
    if package.version > manager.version {
        return (
            "error",
            "package_newer_than_manager",
            "The package is newer than the manager.".to_owned(),
        );
    }
    let needs_install = installed_version.map_or(true, |v| v < package.version);
    if needs_install {
        let budget = deadline.left().saturating_sub(CONNECT_WAIT);
        if budget < Duration::from_secs(10) {
            return (
                "error",
                "download_failed",
                "The job's time is too short to download the package.".to_owned(),
            );
        }
        let file = match agent::download(package, budget) {
            Ok(file) => file,
            Err(f) => return ("error", f.code, f.message),
        };
        let fresh = !installed_before;
        let install_budget = match deadline.left().saturating_sub(CONNECT_WAIT) {
            short if short < Duration::from_secs(30) => deadline.left(),
            left => left,
        };
        if let Err(f) = agent::install(&file.path, package, manager, fresh, install_budget) {
            return ("error", f.code, f.message);
        }
        drop(file);
        changes.add(if fresh { "installed" } else { "upgraded" });
        if !agent::installed(&paths) {
            return (
                "error",
                "install_failed",
                "The installer ended, but the agent is not there.".to_owned(),
            );
        }
        if fresh {
            // NeoDesk installed it: a later ensure may finish the job
            let mine = Managed {
                connection: job.connection.clone(),
                agent_id: String::new(),
                key_fp: String::new(),
            };
            if let Err(why) = store.write(Some(&mine)) {
                return (
                    "error",
                    "config_failed",
                    format!("NeoDesk's own state can't be written ({why})."),
                );
            }
        }
    }
    let agent = match Agent::open(&paths) {
        Ok(Some(agent)) => agent,
        Ok(None) => {
            return (
                "error",
                "install_failed",
                "The agent's folder is not there.".to_owned(),
            )
        }
        Err(err) => return folder_failed(&err, "the agent's folder"),
    };
    let block = text::Block {
        address: manager.address.clone(),
        port: manager.port,
        protocol: manager.protocol.clone(),
        labels: job.labels.clone(),
        audit_file: job.audit_file.then(|| {
            hbb_common::audit::file::path()
                .to_string_lossy()
                .to_string()
        }),
    };
    let next = Managed {
        connection: job.connection.clone(),
        agent_id: enrolment.agent_id.clone(),
        key_fp: enrolment.key_fp(),
    };
    let mut line = match enrolment.keys_line() {
        Ok(line) => line,
        Err(_) => {
            return (
                "error",
                "invalid_job",
                "The enrolment is not valid.".to_owned(),
            )
        }
    };
    let written = write_files(&agent, &block, line.as_bytes(), store, &next, changes);
    job::wipe(&mut line);
    let undo = match written {
        Ok(undo) => undo,
        Err(outcome) => return outcome,
    };
    let fail = |outcome: Outcome, restarted: bool| -> Outcome {
        // The earlier key, configuration and state come back
        undo.restore(&agent, store);
        if restarted {
            let _ = agent::start(true, job_deadline);
        }
        outcome
    };
    let running = agent::service(&paths, deadline) == agent::Service::Running;
    let restart = changes
        .0
        .iter()
        .any(|c| matches!(*c, "config" | "keys" | "upgraded"));
    let mut since = job_started;
    if !running || restart {
        since = SystemTime::now();
        if let Err(f) = agent::start(running, deadline) {
            return fail(("error", f.code, f.message), true);
        }
        changes.add("service");
    }
    let wait = deadline.cap(CONNECT_WAIT);
    if !agent::wait_connected(&agent, since, wait) {
        return fail(
            (
                "error",
                "not_connected",
                format!(
                    "The agent did not connect to {} within {} seconds. The earlier configuration and key were put back.",
                    manager.address,
                    wait.as_secs()
                ),
            ),
            changes.0.contains(&"service"),
        );
    }
    let version = agent.version().map(|v| v.to_string()).unwrap_or_default();
    (
        "ok",
        "",
        if changes.0.is_empty() {
            format!(
                "The Wazuh agent {version} is connected (agent {}); nothing changed.",
                next.agent_id
            )
        } else {
            format!(
                "The Wazuh agent {version} is installed and connected (agent {}).",
                next.agent_id
            )
        },
    )
}

/// The installed agent's version, refused when it can't be read (it could
/// be newer than the package, and no install may downgrade it) or is
/// newer than the manager.
fn installed_version_of(agent: &Agent, manager: text::Version) -> Result<text::Version, Outcome> {
    let Some(version) = agent.version() else {
        return Err((
            "error",
            "version_unreadable",
            "The installed agent's version can't be read. Nothing was changed.".to_owned(),
        ));
    };
    if version > manager {
        return Err((
            "error",
            "agent_newer_than_manager",
            format!("The agent here ({version}) is newer than the manager ({manager})."),
        ));
    }
    Ok(version)
}

/// What a job's writes replaced, to put it back after a failure.
struct Undo {
    conf: Option<Option<Vec<u8>>>,
    keys: Option<Option<Vec<u8>>>,
    state: Option<Option<Managed>>,
}

impl Undo {
    fn restore(mut self, agent: &Agent, store: &dyn StateStore) {
        if let Some(old) = self.keys.take() {
            let _ = agent.put_back("client.keys", old.as_deref());
        }
        if let Some(old) = self.conf.take() {
            let _ = agent.put_back("ossec.conf", old.as_deref());
        }
        if let Some(old) = self.state.take() {
            let _ = store.write(old.as_ref());
        }
    }
}

impl Drop for Undo {
    fn drop(&mut self) {
        if let Some(Some(old)) = self.keys.as_mut() {
            old.iter_mut().for_each(|b| *b = 0);
        }
    }
}

/// Writes NeoDesk's block, `client.keys` and NeoDesk's state, in that
/// order, each only when it changes. Everything is read and checked
/// before the first write; a failed write puts back what was written
/// before it.
fn write_files(
    agent: &Agent,
    block: &text::Block,
    keys_line: &[u8],
    store: &dyn StateStore,
    next: &Managed,
    changes: &mut Changes,
) -> Result<Undo, Outcome> {
    let conf = match agent.conf() {
        Ok(Some(conf)) => conf,
        Ok(None) => {
            return Err((
                "error",
                "config_failed",
                "The agent has no ossec.conf.".to_owned(),
            ))
        }
        Err(err) => return Err(folder_failed(&err, "ossec.conf")),
    };
    let Ok(conf_text) = String::from_utf8(conf.clone()) else {
        return Err((
            "error",
            "config_failed",
            "The agent's configuration is not UTF-8 text.".to_owned(),
        ));
    };
    let next_conf = match text::with_block(&conf_text, block) {
        Ok(next_conf) => next_conf,
        Err(text::Invalid(what)) => {
            return Err((
                "error",
                "config_failed",
                format!("NeoDesk's block can't be written ({what}). Nothing was changed."),
            ))
        }
    };
    let old_keys = match agent.keys_bytes() {
        Ok(old) => old,
        Err(err) => return Err(folder_failed(&err, "client.keys")),
    };
    let old_state = store.read().map_err(|why| {
        (
            "error",
            "config_failed",
            format!("NeoDesk's own state can't be read ({why})."),
        )
    })?;
    let mut undo = Undo {
        conf: None,
        keys: None,
        state: None,
    };
    let failed = |undo: Undo, outcome: Outcome| -> Result<Undo, Outcome> {
        undo.restore(agent, store);
        Err(outcome)
    };
    {
        // Unchanged text is still put right when its owner or mode isn't
        let conf_next = next_conf.as_ref().map_or(&conf[..], |t| t.as_bytes());
        match agent.write_conf(conf_next) {
            Ok(true) => {
                undo.conf = Some(Some(conf.clone()));
                changes.add("config");
            }
            Ok(false) => {}
            Err(err) => {
                let (status, code, _) = folder_failed(&err, "ossec.conf");
                return failed(
                    undo,
                    (
                        status,
                        code,
                        format!("The agent's configuration can't be written: {}", err.kind()),
                    ),
                );
            }
        }
    }
    let mut old_keys = Some(old_keys);
    let wipe_old = |old: &mut Option<Option<Vec<u8>>>| {
        if let Some(Some(bytes)) = old.as_mut() {
            bytes.iter_mut().for_each(|b| *b = 0);
        }
    };
    match agent.write_keys(keys_line) {
        Ok(true) => {
            undo.keys = old_keys.take();
            changes.add("keys");
        }
        Ok(false) => wipe_old(&mut old_keys),
        Err(err) => {
            wipe_old(&mut old_keys);
            let code = if agent::folder_code(&err) == "agent_folder_unsafe" {
                "agent_folder_unsafe"
            } else {
                "keys_failed"
            };
            return failed(
                undo,
                (
                    "error",
                    code,
                    format!("client.keys can't be written: {}", err.kind()),
                ),
            );
        }
    }
    if old_state.as_ref() != Some(next) {
        if let Err(why) = store.write(Some(next)) {
            return failed(
                undo,
                (
                    "error",
                    "config_failed",
                    format!("NeoDesk's own state can't be written ({why}). The earlier configuration and key were put back."),
                ),
            );
        }
        undo.state = Some(old_state);
    }
    Ok(undo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn ensure_job() -> Value {
        json!({
            "v": 1, "action": "ensure", "connection": "conn-1", "ref": "r1",
            "manager": {"address": "wazuh.example.com", "version": "4.14.11"},
            "packages": [{"os": "linux", "arch": "x86_64", "format": "deb", "version": "4.14.11",
                "url": "https://packages.wazuh.com/x.deb", "sha512": "ab".repeat(64)}],
            "labels": {"neodesk.device_id": "123"},
            "enrolment": {"agent_id": "017", "agent_name": "pc-123", "key": "0f".repeat(32)}
        })
    }

    #[test]
    fn an_unprivileged_ensure_changes_nothing_and_says_why() {
        let job = job::parse(&ensure_job()).unwrap();
        let (status, result) = execute(5, &job, Duration::from_secs(60), false);
        if cfg!(target_os = "linux") {
            assert_eq!(status, "permission_denied");
            assert_eq!(result["code"], "not_elevated");
        } else {
            assert_eq!(result["code"], "unsupported_os");
        }
        assert_eq!(result["changes"], json!([]));
        assert_eq!(result["snapshot"]["kind"], "wazuh_agent");
        assert_eq!(result["wazuh_agent"]["v"], 1);
        assert!(
            !result.to_string().contains(&"0f".repeat(32)),
            "the key is in the result"
        );
    }

    #[test]
    fn only_linux_as_root_takes_the_job() {
        assert!(announced("linux", true));
        for (os, elevated) in [
            ("linux", false),
            ("windows", true),
            ("windows", false),
            ("macos", true),
        ] {
            assert!(!announced(os, elevated), "{os} {elevated}");
        }
        for os in ["windows", "macos"] {
            let (status, code, _) = refusal(os, true).unwrap();
            assert_eq!((status, code), ("unsupported", "unsupported_os"), "{os}");
        }
        assert_eq!(refusal("linux", false).unwrap().1, "not_elevated");
        assert!(refusal("linux", true).is_none());
    }

    #[test]
    fn report_runs_anywhere_and_holds_every_member() {
        let job = job::parse(&json!({"v": 1, "action": "report"})).unwrap();
        let (status, result) = execute(6, &job, Duration::from_secs(30), false);
        assert_eq!(status, "ok");
        let report = &result["wazuh_agent"];
        for member in [
            "supported",
            "readable",
            "installed",
            "managed",
            "version",
            "agent_id",
            "key_fp",
            "manager",
            "service",
            "state",
            "last_keepalive",
            "last_ack",
            "error",
        ] {
            assert!(report.get(member).is_some(), "{member} is missing");
        }
        assert_eq!(result["snapshot"]["data"], *report);
    }

    fn fp(c: char) -> String {
        c.to_string().repeat(64)
    }

    fn keys(id: &str, key_fp: &str) -> Keys {
        Keys {
            agent_id: (!id.is_empty()).then(|| id.to_owned()),
            key_fp: (!key_fp.is_empty()).then(|| key_fp.to_owned()),
        }
    }

    fn managed(connection: &str, id: &str, key_fp: &str) -> Managed {
        Managed {
            connection: connection.to_owned(),
            agent_id: id.to_owned(),
            key_fp: key_fp.to_owned(),
        }
    }

    #[test]
    fn only_an_agent_of_neodesks_own_state_is_changed() {
        let mine = managed("conn-1", "017", &fp('a'));
        assert!(ownership(Some(&mine), &keys("017", &fp('a')), "conn-1", false).is_ok());
        // Installed by NeoDesk, not enrolled yet
        let fresh = managed("conn-1", "", "");
        assert!(ownership(Some(&fresh), &keys("", ""), "conn-1", false).is_ok());
        let code = |state: Option<&Managed>, k: Keys, conn: &str| {
            ownership(state, &k, conn, false).unwrap_err().1
        };
        assert_eq!(
            code(None, keys("017", &fp('a')), "conn-1"),
            "agent_not_managed"
        );
        assert_eq!(code(None, keys("", ""), "conn-1"), "agent_not_managed");
        assert_eq!(
            code(Some(&mine), keys("017", &fp('a')), "conn-2"),
            "agent_managed_elsewhere"
        );
        assert_eq!(
            code(Some(&mine), keys("018", &fp('a')), "conn-1"),
            "agent_managed_elsewhere"
        );
        assert_eq!(
            code(Some(&mine), keys("017", &fp('b')), "conn-1"),
            "agent_managed_elsewhere"
        );
        assert_eq!(
            code(Some(&fresh), keys("017", &fp('a')), "conn-1"),
            "agent_managed_elsewhere"
        );
        // The take-over flag (C4) passes both
        assert!(ownership(None, &keys("017", &fp('a')), "conn-1", true).is_ok());
        assert!(ownership(Some(&mine), &keys("018", &fp('b')), "conn-2", true).is_ok());
    }

    #[test]
    fn the_state_file_takes_only_its_own_form() {
        let mine = managed("conn-1", "017", &fp('a'));
        assert_eq!(Managed::parse(&mine.json()), Some(mine.clone()));
        let fresh = managed("conn-1", "", "");
        assert_eq!(Managed::parse(&fresh.json()), Some(fresh));
        for bad in [
            managed("", "017", &fp('a')),
            managed("conn 1", "017", &fp('a')),
            managed("conn-1", "017", ""),
            managed("conn-1", "", &fp('a')),
            managed("conn-1", "17", &fp('a')),
            managed("conn-1", "017", &fp('A')),
        ] {
            assert_eq!(Managed::parse(&bad.json()), None, "{bad:?}");
        }
        assert_eq!(
            Managed::parse(b"{\"v\":2,\"connection\":\"c\",\"agent_id\":\"\",\"key_fp\":\"\"}"),
            None
        );
        assert_eq!(Managed::parse(b"not json"), None);
    }

    /// NeoDesk's state in memory, failing writes on request.
    struct MemoryState {
        state: RefCell<Option<Managed>>,
        fail_writes: bool,
    }

    impl StateStore for MemoryState {
        fn read(&self) -> Result<Option<Managed>, String> {
            Ok(self.state.borrow().clone())
        }
        fn write(&self, state: Option<&Managed>) -> Result<(), String> {
            if self.fail_writes {
                return Err("refused".to_owned());
            }
            *self.state.borrow_mut() = state.cloned();
            Ok(())
        }
    }

    #[cfg(target_os = "linux")]
    struct Fake {
        root: std::path::PathBuf,
    }

    #[cfg(target_os = "linux")]
    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// An agent's folder with a stock ossec.conf and an old key.
    #[cfg(target_os = "linux")]
    fn fake_agent() -> (Fake, agent::Paths) {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!(
            "neodesk-wazuh-mod-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(root.join("ossec/etc")).unwrap();
        for dir in ["", "ossec"] {
            std::fs::set_permissions(root.join(dir), std::fs::Permissions::from_mode(0o750))
                .unwrap();
        }
        std::fs::write(
            root.join("ossec/etc/ossec.conf"),
            b"<ossec_config>\n</ossec_config>\n",
        )
        .unwrap();
        std::fs::write(
            root.join("ossec/etc/client.keys"),
            format!("016 old any {}\n", "1".repeat(64)),
        )
        .unwrap();
        let paths = agent::test_paths(&root);
        (Fake { root }, paths)
    }

    #[cfg(target_os = "linux")]
    fn block() -> text::Block {
        text::Block {
            address: "wazuh.example.com".to_owned(),
            port: 1514,
            protocol: "tcp".to_owned(),
            labels: ["123".to_owned(), String::new(), String::new()],
            audit_file: None,
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_failed_write_puts_the_earlier_key_and_configuration_back() {
        let (fake, paths) = fake_agent();
        let conf_before = std::fs::read(&paths.dir.join("etc/ossec.conf")).unwrap();
        let keys_before = std::fs::read(&paths.dir.join("etc/client.keys")).unwrap();
        let agent = Agent::open(&paths).unwrap().unwrap();
        let old = managed(
            "conn-1",
            "016",
            &agent::key_fingerprint("1".repeat(64).as_bytes()),
        );
        let next = managed("conn-1", "017", &fp('c'));
        let line = format!("017 pc-123 any {}\n", "0f".repeat(32));
        // The state can't be written: key and configuration go back
        let store = MemoryState {
            state: RefCell::new(Some(old.clone())),
            fail_writes: true,
        };
        let mut changes = Changes::default();
        let err = write_files(
            &agent,
            &block(),
            line.as_bytes(),
            &store,
            &next,
            &mut changes,
        )
        .err()
        .unwrap();
        assert_eq!(err.1, "config_failed");
        assert_eq!(
            std::fs::read(&paths.dir.join("etc/ossec.conf")).unwrap(),
            conf_before
        );
        assert_eq!(
            std::fs::read(&paths.dir.join("etc/client.keys")).unwrap(),
            keys_before
        );
        // Written, then a later step fails: undo brings back all three
        let store = MemoryState {
            state: RefCell::new(Some(old.clone())),
            fail_writes: false,
        };
        let mut changes = Changes::default();
        let undo = write_files(
            &agent,
            &block(),
            line.as_bytes(),
            &store,
            &next,
            &mut changes,
        )
        .unwrap();
        assert_eq!(changes.0, ["config", "keys"]);
        assert_eq!(
            std::fs::read(&paths.dir.join("etc/client.keys")).unwrap(),
            line.as_bytes()
        );
        assert_eq!(*store.state.borrow(), Some(next.clone()));
        undo.restore(&agent, &store);
        assert_eq!(
            std::fs::read(&paths.dir.join("etc/ossec.conf")).unwrap(),
            conf_before
        );
        assert_eq!(
            std::fs::read(&paths.dir.join("etc/client.keys")).unwrap(),
            keys_before
        );
        assert_eq!(*store.state.borrow(), Some(old));
        // A second run with the same job writes nothing
        let mut changes = Changes::default();
        drop(
            write_files(
                &agent,
                &block(),
                line.as_bytes(),
                &store,
                &next,
                &mut changes,
            )
            .unwrap(),
        );
        let mut again = Changes::default();
        drop(write_files(&agent, &block(), line.as_bytes(), &store, &next, &mut again).unwrap());
        assert!(again.0.is_empty(), "{:?}", again.0);
        // The same text with other rights is put right
        use std::os::unix::fs::PermissionsExt;
        let conf_path = paths.dir.join("etc/ossec.conf");
        std::fs::set_permissions(&conf_path, std::fs::Permissions::from_mode(0o666)).unwrap();
        let mut fixed = Changes::default();
        drop(write_files(&agent, &block(), line.as_bytes(), &store, &next, &mut fixed).unwrap());
        assert_eq!(fixed.0, ["config"]);
        use std::os::unix::fs::MetadataExt;
        assert_eq!(
            std::fs::metadata(&conf_path).unwrap().mode() & 0o7777,
            0o660
        );
        drop(fake);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_unsafe_name_stops_before_anything_is_written() {
        let (fake, paths) = fake_agent();
        let conf_before = std::fs::read(&paths.dir.join("etc/ossec.conf")).unwrap();
        std::fs::remove_file(&paths.dir.join("etc/client.keys")).unwrap();
        std::os::unix::fs::symlink(
            fake.root.join("elsewhere"),
            &paths.dir.join("etc/client.keys"),
        )
        .unwrap();
        let agent = Agent::open(&paths).unwrap().unwrap();
        let store = MemoryState {
            state: RefCell::new(None),
            fail_writes: false,
        };
        let next = managed("conn-1", "017", &fp('c'));
        let mut changes = Changes::default();
        let err = write_files(
            &agent,
            &block(),
            b"017 pc any x\n",
            &store,
            &next,
            &mut changes,
        )
        .err()
        .unwrap();
        assert_eq!(err.1, "agent_folder_unsafe");
        assert_eq!(
            std::fs::read(&paths.dir.join("etc/ossec.conf")).unwrap(),
            conf_before
        );
        assert!(changes.0.is_empty());
        assert!(!fake.root.join("elsewhere").exists());
        assert_eq!(*store.state.borrow(), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_unreadable_version_is_refused_before_any_install() {
        let (_fake, paths) = fake_agent();
        let agent = Agent::open(&paths).unwrap().unwrap();
        let manager = text::Version(4, 14, 11);
        assert_eq!(
            installed_version_of(&agent, manager).unwrap_err().1,
            "version_unreadable"
        );
        // A link at VERSION.json is not read
        std::os::unix::fs::symlink("/etc/hostname", paths.dir.join("VERSION.json")).unwrap();
        assert_eq!(
            installed_version_of(&agent, manager).unwrap_err().1,
            "version_unreadable"
        );
        std::fs::remove_file(paths.dir.join("VERSION.json")).unwrap();
        std::fs::write(
            paths.dir.join("VERSION.json"),
            br#"{"version": "v4.14.12"}"#,
        )
        .unwrap();
        assert_eq!(
            installed_version_of(&agent, manager).unwrap_err().1,
            "agent_newer_than_manager"
        );
        std::fs::write(paths.dir.join("VERSION.json"), br#"{"version": "v4.10.5"}"#).unwrap();
        assert_eq!(
            installed_version_of(&agent, manager).unwrap(),
            text::Version(4, 10, 5)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn connected_counts_only_from_a_state_file_written_after_the_start() {
        let (_fake, paths) = fake_agent();
        std::fs::create_dir_all(paths.dir.join("var/run")).unwrap();
        std::fs::write(
            paths.dir.join("var/run/wazuh-agentd.state"),
            b"status='connected'\n",
        )
        .unwrap();
        let agent = Agent::open(&paths).unwrap().unwrap();
        let written = std::fs::metadata(paths.dir.join("var/run/wazuh-agentd.state"))
            .unwrap()
            .modified()
            .unwrap();
        // Started after the file was written: it says nothing
        let later = written + Duration::from_secs(1);
        assert!(!agent::wait_connected(&agent, later, Duration::ZERO));
        assert!(agent::wait_connected(&agent, written, Duration::ZERO));
    }

    #[test]
    fn a_deadline_caps_every_step() {
        let deadline = Deadline::after(Duration::from_secs(30));
        assert!(deadline.cap(Duration::from_secs(90)) <= Duration::from_secs(30));
        assert_eq!(deadline.cap(Duration::from_secs(5)), Duration::from_secs(5));
        assert!(deadline.minus(Duration::from_secs(20)).left() <= Duration::from_secs(10));
        assert_eq!(
            Deadline::after(Duration::ZERO).cap(Duration::from_secs(20)),
            Duration::ZERO
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_report_reads_the_fingerprint_and_managed_from_neodesks_state() {
        let (_fake, paths) = fake_agent();
        std::fs::create_dir_all(paths.dir.join("bin")).unwrap();
        std::fs::write(paths.dir.join("bin/wazuh-agentd"), b"").unwrap();
        let old_fp = agent::key_fingerprint("1".repeat(64).as_bytes());
        let deadline = Deadline::after(Duration::from_secs(30));
        let report = agent::read_report(&paths, None, deadline);
        assert_eq!(
            (report.agent_id.as_str(), report.key_fp.as_str()),
            ("016", old_fp.as_str())
        );
        assert!(!report.managed);
        let mine = managed("conn-1", "016", &old_fp);
        assert!(agent::read_report(&paths, Some(&mine), deadline).managed);
        let other = managed("conn-1", "016", &fp('b'));
        assert!(!agent::read_report(&paths, Some(&other), deadline).managed);
        let json = agent::read_report(&paths, Some(&mine), deadline)
            .json()
            .to_string();
        assert!(!json.contains(&"1".repeat(64)), "the key is in the report");
    }
}
