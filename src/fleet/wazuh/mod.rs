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
/// "NeoDesk's own state"): the connection, the manager and the
/// registration it enrolled the agent with, the digest of the block it
/// wrote, and that the install finished. A record without a finished
/// install proves nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Managed {
    pub connection: String,
    pub manager_address: String,
    pub manager_port: u16,
    pub agent_id: String,
    pub key_fp: String,
    pub block: String,
    pub installed: bool,
}

impl Managed {
    /// The record in `bytes`; None when it is not one in every field. An
    /// empty identity is never one.
    pub fn parse(bytes: &[u8]) -> Option<Managed> {
        let v: Value = serde_json::from_slice(bytes).ok()?;
        if v.get("v").and_then(Value::as_i64) != Some(1) {
            return None;
        }
        let field = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        let m = Managed {
            connection: field("connection")?,
            manager_address: field("manager_address")?,
            manager_port: u16::try_from(v.get("manager_port")?.as_u64()?).ok()?,
            agent_id: field("agent_id")?,
            key_fp: field("key_fp")?,
            block: field("block")?,
            installed: v.get("installed")?.as_bool()?,
        };
        let token = |t: &str| {
            (1..=64).contains(&t.len())
                && t.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        };
        (token(&m.connection)
            && text::check_address(&m.manager_address).is_ok()
            && m.manager_port > 0
            && text::is_agent_id(&m.agent_id)
            && text::is_fingerprint(&m.key_fp)
            && text::is_fingerprint(&m.block))
        .then_some(m)
    }

    pub fn json(&self) -> Vec<u8> {
        json!({"v": 1, "connection": self.connection, "manager_address": self.manager_address,
            "manager_port": self.manager_port, "agent_id": self.agent_id, "key_fp": self.key_fp,
            "block": self.block, "installed": self.installed})
        .to_string()
        .into_bytes()
    }

    /// Whether this is a finished install whose agent id and key
    /// `client.keys` holds.
    pub fn matches(&self, keys: &Keys) -> bool {
        self.installed
            && keys.agent_id.as_deref() == Some(self.agent_id.as_str())
            && keys.key_fp.as_deref() == Some(self.key_fp.as_str())
    }

    /// Whether this record is for the same connection, manager and
    /// registration as `other`.
    fn same_enrolment(&self, other: &Managed) -> bool {
        self.connection == other.connection
            && self.manager_address == other.manager_address
            && self.manager_port == other.manager_port
            && self.agent_id == other.agent_id
            && self.key_fp == other.key_fp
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

/// The manager of the agent NeoDesk installed here, with its port: the
/// isolation keeps it reachable (docs/response-actions.md). None without
/// a finished install of NeoDesk's.
pub fn managed_manager() -> Option<(String, u16)> {
    if !capable() {
        return None;
    }
    StateFolder
        .read()
        .ok()
        .flatten()
        .filter(|m| m.installed)
        .map(|m| (m.manager_address, m.manager_port))
}

/// Whether ensure may change the agent that is here, by NeoDesk's own
/// state: only an agent whose install NeoDesk finished for this
/// connection, this manager and this registration, still with the agent
/// id and key NeoDesk wrote. There is no take-over yet (W74): the job's
/// `take_over` changes nothing.
fn ownership(state: Option<&Managed>, keys: &Keys, want: &Managed) -> Result<(), Outcome> {
    match state.filter(|m| m.installed) {
        None => Err((
            "error",
            "agent_not_managed",
            "A Wazuh agent that NeoDesk didn't install is already here. NeoDesk left it as it is."
                .to_owned(),
        )),
        Some(m) if !m.same_enrolment(want) || !m.matches(keys) => Err((
            "error",
            "agent_managed_elsewhere",
            "The Wazuh agent here is enrolled with another manager or registration. NeoDesk left it as it is."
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
    if let Some(refused) = refusal(agent::os(), elevated) {
        return refused;
    }
    let outcome = ensure_steps(job, job_deadline, changes, store);
    if outcome.0 != "ok" {
        forget_unfinished(store);
    }
    outcome
}

/// After a failed ensure: a record without a finished install (or one
/// that doesn't parse) proves nothing and goes.
fn forget_unfinished(store: &dyn StateStore) {
    if let Ok(state) = store.read() {
        if state.map_or(true, |m| !m.installed) {
            let _ = store.write(None);
        }
    }
}

fn ensure_steps(
    job: &Job,
    job_deadline: Deadline,
    changes: &mut Changes,
    store: &dyn StateStore,
) -> Outcome {
    let job_started = SystemTime::now();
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
    // What NeoDesk's state will say once this install finished; the block
    // digest comes when the block is written
    let mut next = Managed {
        connection: job.connection.clone(),
        manager_address: manager.address.clone(),
        manager_port: manager.port,
        agent_id: enrolment.agent_id.clone(),
        key_fp: enrolment.key_fp(),
        block: String::new(),
        installed: true,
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
        if let Err(refused) = ownership(state.as_ref(), &keys, &next) {
            return refused;
        }
        match installed_version_of(&agent, manager.version) {
            Ok(version) => installed_version = Some(version),
            Err(refused) => return refused,
        }
    }
    // The block found must be the one NeoDesk wrote; on an agent this job
    // installs there is none
    let expect_block = state
        .as_ref()
        .filter(|_| installed_before)
        .map(|m| m.block.clone());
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
    let staging = match agent.staging() {
        Ok(staging) => staging,
        Err(err) => return folder_failed(&err, "the staging folder in the agent's folder"),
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
    let written = write_files(
        &agent,
        &staging,
        &block,
        line.as_bytes(),
        expect_block.as_deref(),
        changes,
    );
    job::wipe(&mut line);
    let (undo, block_text) = match written {
        Ok(written) => written,
        Err(outcome) => return outcome,
    };
    next.block = agent::block_digest(&block_text);
    let fail = |undo: Undo, outcome: Outcome, restarted: bool| -> Outcome {
        // The earlier key and configuration come back
        let outcome = undone(undo, &agent, &staging, outcome);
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
            return fail(undo, ("error", f.code, f.message), true);
        }
        changes.add("service");
    }
    let wait = deadline.cap(CONNECT_WAIT);
    if !agent::wait_connected(&agent, since, wait) {
        let restarted = changes.0.contains(&"service");
        return fail(
            undo,
            (
                "error",
                "not_connected",
                format!(
                    "The agent did not connect to {} within {} seconds. The earlier configuration and key were put back.",
                    manager.address,
                    wait.as_secs()
                ),
            ),
            restarted,
        );
    }
    // The install finished: NeoDesk's state says so
    if state.as_ref() != Some(&next) {
        if let Err(why) = store.write(Some(&next)) {
            let restarted = changes.0.contains(&"service");
            return fail(
                undo,
                (
                    "error",
                    "config_failed",
                    format!("NeoDesk's own state can't be written ({why}). The earlier configuration and key were put back."),
                ),
                restarted,
            );
        }
    }
    drop(undo);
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

/// What a job's writes replaced, to put it back after a failure: per
/// file the earlier bytes (None: no file) and the file this job wrote.
struct Undo {
    conf: Option<(Option<Vec<u8>>, agent::FileId)>,
    keys: Option<(Option<Vec<u8>>, agent::FileId)>,
}

impl Undo {
    /// Puts the earlier files back, each only while its name still holds
    /// the file this job wrote. Names what couldn't be put back.
    fn restore(mut self, agent: &Agent, staging: &agent::Staging) -> Result<(), String> {
        let mut failed = Vec::new();
        if let Some((old, written)) = self.keys.take() {
            let mut old = old;
            if agent
                .put_back(staging, "client.keys", old.as_deref(), written)
                .is_err()
            {
                failed.push("client.keys");
            }
            if let Some(bytes) = old.as_mut() {
                bytes.iter_mut().for_each(|b| *b = 0);
            }
        }
        if let Some((old, written)) = self.conf.take() {
            if agent
                .put_back(staging, "ossec.conf", old.as_deref(), written)
                .is_err()
            {
                failed.push("ossec.conf");
            }
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(failed.join(" and "))
        }
    }
}

impl Drop for Undo {
    fn drop(&mut self) {
        if let Some((Some(old), _)) = self.keys.as_mut() {
            old.iter_mut().for_each(|b| *b = 0);
        }
    }
}

/// `outcome` after putting the earlier files back; a rollback that fails
/// is an outcome of its own, `rollback_failed`.
fn undone(undo: Undo, agent: &Agent, staging: &agent::Staging, outcome: Outcome) -> Outcome {
    match undo.restore(agent, staging) {
        Ok(()) => outcome,
        Err(what) => (
            "error",
            "rollback_failed",
            format!(
                "{} Putting back the earlier {what} failed as well: the agent's files may hold this job's version.",
                outcome.2
            ),
        ),
    }
}

/// Writes NeoDesk's block and `client.keys`, in that order, each only
/// when it changes and only while its name still holds the file that was
/// read. Everything is read and checked before the first write: the block
/// found must be the one NeoDesk wrote (`expect_block`, its digest; None:
/// there must be none). A failed write puts back what was written before
/// it. Gives the undo and the block's text as written.
fn write_files(
    agent: &Agent,
    staging: &agent::Staging,
    block: &text::Block,
    keys_line: &[u8],
    expect_block: Option<&str>,
    changes: &mut Changes,
) -> Result<(Undo, String), Outcome> {
    let (conf, conf_id) = match agent.conf_read() {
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
    let Ok(conf_text) = std::str::from_utf8(&conf) else {
        return Err((
            "error",
            "config_failed",
            "The agent's configuration is not UTF-8 text.".to_owned(),
        ));
    };
    let ours = |found: Option<&str>| match (found, expect_block) {
        (None, None) => Ok(()),
        (Some(found), Some(digest))
            if text::single_element(found) && agent::block_digest(found) == digest =>
        {
            Ok(())
        }
        _ => Err(text::Invalid("block_changed")),
    };
    let (next_conf, block_text) =
        match text::with_block(conf_text, block, ours, agent::MAX_CONF as usize) {
            Ok(done) => done,
            Err(text::Invalid("block_changed")) => {
                return Err((
                    "error",
                    "block_changed",
                    "NeoDesk's block in ossec.conf is not the one NeoDesk wrote. NeoDesk left the file as it is."
                        .to_owned(),
                ))
            }
            Err(text::Invalid(what)) => {
                return Err((
                    "error",
                    "config_failed",
                    format!("NeoDesk's block can't be written ({what}). Nothing was changed."),
                ))
            }
        };
    let (old_keys, keys_id) = match agent.keys_read() {
        Ok(Some((bytes, id))) => (Some(bytes), Some(id)),
        Ok(None) => (None, None),
        Err(err) => return Err(folder_failed(&err, "client.keys")),
    };
    let mut undo = Undo {
        conf: None,
        keys: None,
    };
    let write_failed = |err: &std::io::Error, what: &str| -> Outcome {
        match agent::folder_code(err) {
            "file_changed" => (
                "error",
                "file_changed",
                format!("{what} changed while NeoDesk was writing it. NeoDesk left it as it is."),
            ),
            "agent_folder_unsafe" => folder_failed(err, what),
            _ => (
                "error",
                if what == "client.keys" {
                    "keys_failed"
                } else {
                    "config_failed"
                },
                format!("{what} can't be written: {}", err.kind()),
            ),
        }
    };
    {
        // Unchanged text is still put right when its owner or mode isn't
        let conf_next = next_conf.as_ref().map_or(&conf[..], |t| t.as_bytes());
        match agent.write_conf(staging, conf_next, Some(conf_id)) {
            Ok(Some(written)) => {
                undo.conf = Some((Some(conf.clone()), written));
                changes.add("config");
            }
            Ok(None) => {}
            Err(err) => {
                let mut old_keys = old_keys;
                if let Some(bytes) = old_keys.as_mut() {
                    bytes.iter_mut().for_each(|b| *b = 0);
                }
                return Err(write_failed(&err, "ossec.conf"));
            }
        }
    }
    let mut old_keys = old_keys;
    match agent.write_keys(staging, keys_line, keys_id) {
        Ok(Some(written)) => {
            undo.keys = Some((old_keys.take(), written));
            changes.add("keys");
        }
        Ok(None) => {}
        Err(err) => {
            if let Some(bytes) = old_keys.as_mut() {
                bytes.iter_mut().for_each(|b| *b = 0);
            }
            let outcome = write_failed(&err, "client.keys");
            return Err(undone(undo, agent, staging, outcome));
        }
    }
    if let Some(bytes) = old_keys.as_mut() {
        bytes.iter_mut().for_each(|b| *b = 0);
    }
    Ok((undo, block_text))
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
            manager_address: "wazuh.example.com".to_owned(),
            manager_port: 1514,
            agent_id: id.to_owned(),
            key_fp: key_fp.to_owned(),
            block: fp('d'),
            installed: true,
        }
    }

    #[test]
    fn only_an_agent_of_neodesks_own_finished_install_is_changed() {
        let mine = managed("conn-1", "017", &fp('a'));
        let here = keys("017", &fp('a'));
        assert!(ownership(Some(&mine), &here, &mine).is_ok());
        let code = |state: Option<&Managed>, k: &Keys, want: &Managed| {
            ownership(state, k, want).unwrap_err().1
        };
        assert_eq!(code(None, &here, &mine), "agent_not_managed");
        // A record without a finished install proves nothing
        let unfinished = Managed {
            installed: false,
            ..mine.clone()
        };
        assert_eq!(code(Some(&unfinished), &here, &mine), "agent_not_managed");
        // Another connection, manager or registration in the job
        for want in [
            managed("conn-2", "017", &fp('a')),
            Managed {
                manager_address: "other.example.com".to_owned(),
                ..mine.clone()
            },
            Managed {
                manager_port: 1515,
                ..mine.clone()
            },
            managed("conn-1", "018", &fp('a')),
            managed("conn-1", "017", &fp('b')),
        ] {
            assert_eq!(
                code(Some(&mine), &here, &want),
                "agent_managed_elsewhere",
                "{want:?}"
            );
        }
        // client.keys holds another agent or key than the record
        for found in [keys("018", &fp('a')), keys("017", &fp('b')), keys("", "")] {
            assert_eq!(
                code(Some(&mine), &found, &mine),
                "agent_managed_elsewhere",
                "{found:?}"
            );
        }
    }

    #[test]
    fn the_state_file_takes_only_its_own_form() {
        let mine = managed("conn-1", "017", &fp('a'));
        assert_eq!(Managed::parse(&mine.json()), Some(mine.clone()));
        for bad in [
            managed("", "017", &fp('a')),
            managed("conn 1", "017", &fp('a')),
            managed("conn-1", "017", ""),
            managed("conn-1", "", &fp('a')),
            managed("conn-1", "", ""),
            managed("conn-1", "17", &fp('a')),
            managed("conn-1", "017", &fp('A')),
            Managed {
                block: String::new(),
                ..mine.clone()
            },
            Managed {
                manager_address: "bad host".to_owned(),
                ..mine.clone()
            },
            Managed {
                manager_port: 0,
                ..mine.clone()
            },
        ] {
            assert_eq!(Managed::parse(&bad.json()), None, "{bad:?}");
        }
        // The form of the earlier version is no record
        assert_eq!(
            Managed::parse(br#"{"v":1,"connection":"c","agent_id":"","key_fp":""}"#),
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

    #[test]
    fn a_failed_ensure_removes_a_record_without_a_finished_install() {
        let mine = managed("conn-1", "017", &fp('a'));
        let store = MemoryState {
            state: RefCell::new(Some(mine.clone())),
            fail_writes: false,
        };
        forget_unfinished(&store);
        assert_eq!(*store.state.borrow(), Some(mine.clone()));
        *store.state.borrow_mut() = Some(Managed {
            installed: false,
            ..mine
        });
        forget_unfinished(&store);
        assert_eq!(*store.state.borrow(), None);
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
    fn read(paths: &agent::Paths, name: &str) -> Vec<u8> {
        std::fs::read(paths.dir.join("etc").join(name)).unwrap()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_failed_step_puts_the_earlier_key_and_configuration_back() {
        let (fake, paths) = fake_agent();
        let conf_before = read(&paths, "ossec.conf");
        let keys_before = read(&paths, "client.keys");
        let agent = Agent::open(&paths).unwrap().unwrap();
        let staging = agent.staging().unwrap();
        let line = format!("017 pc-123 any {}\n", "0f".repeat(32));
        let mut changes = Changes::default();
        let (undo, text) = write_files(
            &agent,
            &staging,
            &block(),
            line.as_bytes(),
            None,
            &mut changes,
        )
        .unwrap();
        assert_eq!(changes.0, ["config", "keys"]);
        assert_eq!(read(&paths, "client.keys"), line.as_bytes());
        // A later step fails: both files come back, the outcome stays
        let outcome = undone(
            undo,
            &agent,
            &staging,
            ("error", "not_connected", "x".to_owned()),
        );
        assert_eq!(outcome.1, "not_connected");
        assert_eq!(read(&paths, "ossec.conf"), conf_before);
        assert_eq!(read(&paths, "client.keys"), keys_before);
        // Written again; a second run with the block's digest writes nothing
        let mut changes = Changes::default();
        drop(
            write_files(
                &agent,
                &staging,
                &block(),
                line.as_bytes(),
                None,
                &mut changes,
            )
            .unwrap(),
        );
        let digest = agent::block_digest(&text);
        let mut again = Changes::default();
        drop(
            write_files(
                &agent,
                &staging,
                &block(),
                line.as_bytes(),
                Some(&digest),
                &mut again,
            )
            .unwrap(),
        );
        assert!(again.0.is_empty(), "{:?}", again.0);
        // The same text with other rights is put right
        use std::os::unix::fs::PermissionsExt;
        let conf_path = paths.dir.join("etc/ossec.conf");
        std::fs::set_permissions(&conf_path, std::fs::Permissions::from_mode(0o666)).unwrap();
        let mut fixed = Changes::default();
        drop(
            write_files(
                &agent,
                &staging,
                &block(),
                line.as_bytes(),
                Some(&digest),
                &mut fixed,
            )
            .unwrap(),
        );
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
    fn a_failing_rollback_is_reported_with_its_own_code() {
        let (_fake, paths) = fake_agent();
        let agent = Agent::open(&paths).unwrap().unwrap();
        let staging = agent.staging().unwrap();
        let line = format!("017 pc-123 any {}\n", "0f".repeat(32));
        let mut changes = Changes::default();
        let (undo, _) = write_files(
            &agent,
            &staging,
            &block(),
            line.as_bytes(),
            None,
            &mut changes,
        )
        .unwrap();
        // Someone else writes client.keys after the job did
        std::fs::write(paths.dir.join("etc/client.keys"), b"someone else\n").unwrap();
        let outcome = undone(
            undo,
            &agent,
            &staging,
            ("error", "not_connected", "x".to_owned()),
        );
        assert_eq!((outcome.0, outcome.1), ("error", "rollback_failed"));
        assert!(outcome.2.contains("client.keys"), "{}", outcome.2);
        // That file is left as it is
        assert_eq!(read(&paths, "client.keys"), b"someone else\n");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_block_someone_changed_is_left_and_reported() {
        let (_fake, paths) = fake_agent();
        let agent = Agent::open(&paths).unwrap().unwrap();
        let staging = agent.staging().unwrap();
        let line = format!("017 pc-123 any {}\n", "0f".repeat(32));
        let mut changes = Changes::default();
        let (undo, text) = write_files(
            &agent,
            &staging,
            &block(),
            line.as_bytes(),
            None,
            &mut changes,
        )
        .unwrap();
        drop(undo);
        let digest = agent::block_digest(&text);
        let conf = String::from_utf8(read(&paths, "ossec.conf")).unwrap();
        let keys_now = read(&paths, "client.keys");
        for edited in [
            conf.replace("<enabled>no</enabled>", "<enabled>yes</enabled>"),
            conf.replace(
                "</ossec_config>\n<!-- NeoDesk end",
                "</ossec_config>\n<ossec_config></ossec_config>\n<!-- NeoDesk end",
            ),
        ] {
            assert_ne!(edited, conf);
            std::fs::write(paths.dir.join("etc/ossec.conf"), &edited).unwrap();
            let mut changes = Changes::default();
            let err = write_files(
                &agent,
                &staging,
                &block(),
                line.as_bytes(),
                Some(&digest),
                &mut changes,
            )
            .err()
            .unwrap();
            assert_eq!(err.1, "block_changed");
            assert_eq!(read(&paths, "ossec.conf"), edited.as_bytes());
            assert_eq!(read(&paths, "client.keys"), keys_now);
            assert!(changes.0.is_empty());
        }
        // A block where NeoDesk's state names none is not taken either
        std::fs::write(paths.dir.join("etc/ossec.conf"), &conf).unwrap();
        let mut changes = Changes::default();
        let err = write_files(
            &agent,
            &staging,
            &block(),
            line.as_bytes(),
            None,
            &mut changes,
        )
        .err()
        .unwrap();
        assert_eq!(err.1, "block_changed");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_unsafe_name_stops_before_anything_is_written() {
        let (fake, paths) = fake_agent();
        let conf_before = read(&paths, "ossec.conf");
        std::fs::remove_file(&paths.dir.join("etc/client.keys")).unwrap();
        std::os::unix::fs::symlink(
            fake.root.join("elsewhere"),
            &paths.dir.join("etc/client.keys"),
        )
        .unwrap();
        let agent = Agent::open(&paths).unwrap().unwrap();
        let staging = agent.staging().unwrap();
        let mut changes = Changes::default();
        let err = write_files(
            &agent,
            &staging,
            &block(),
            b"017 pc any x\n",
            None,
            &mut changes,
        )
        .err()
        .unwrap();
        assert_eq!(err.1, "agent_folder_unsafe");
        assert_eq!(read(&paths, "ossec.conf"), conf_before);
        assert!(changes.0.is_empty());
        assert!(!fake.root.join("elsewhere").exists());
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
        // A record of an install that didn't finish proves nothing
        let unfinished = Managed {
            installed: false,
            ..mine.clone()
        };
        assert!(!agent::read_report(&paths, Some(&unfinished), deadline).managed);
        let other = managed("conn-1", "016", &fp('b'));
        assert!(!agent::read_report(&paths, Some(&other), deadline).managed);
        let json = agent::read_report(&paths, Some(&mine), deadline)
            .json()
            .to_string();
        assert!(!json.contains(&"1".repeat(64)), "the key is in the report");
    }
}
