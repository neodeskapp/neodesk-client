//! The `wazuh_agent` fleet task: install, enrol and report the Wazuh
//! agent on this computer. The wire format, what each step does and what
//! the report can and can't prove are in docs/wazuh-agent-job.md.
//!
//! The enrolment key arrives in the sealed heartbeat answer, lives in the
//! [`job::Enrolment`] of the running task (wiped when it is dropped) and
//! goes nowhere but `client.keys`: no log line, result, error text or
//! snapshot holds it, and the report reads only the first field of
//! `client.keys`.

mod agent;
pub mod job;
pub mod text;

use std::time::{Duration, Instant};

use hbb_common::log;
use serde_json::{json, Value};

pub use job::{Action, Job};

/// The capability the client lists in its identity.
pub const CAPABILITY: &str = "wazuh_agent_v1";

/// How long ensure waits for the agent to connect.
const CONNECT_WAIT: Duration = Duration::from_secs(90);

/// The agent's report now (docs/wazuh-agent-job.md, "The report").
pub fn report() -> Value {
    agent::read_report(&agent::paths()).json()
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
    let mut changes = Changes::default();
    let (status, code, output) = match job.action {
        Action::Report => ("ok", "", "The Wazuh agent was read.".to_owned()),
        Action::Ensure => ensure(job, timeout, elevated, &mut changes),
    };
    let report = report();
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

fn ensure(job: &Job, timeout: Duration, elevated: bool, changes: &mut Changes) -> Outcome {
    let started = Instant::now();
    if !cfg!(any(windows, target_os = "linux")) {
        return (
            "unsupported",
            "unsupported_os",
            "This version installs the Wazuh agent on Windows and Linux only.".to_owned(),
        );
    }
    if !elevated {
        return (
            "permission_denied",
            "not_elevated",
            "This device can't run tasks that need administrator rights.".to_owned(),
        );
    }
    let Some(manager) = job.manager.as_ref() else {
        return (
            "error",
            "invalid_job",
            "The job names no manager.".to_owned(),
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
    let before = agent::read_report(&paths);
    if before.installed && !before.managed && !job.manage_existing {
        return (
            "error",
            "agent_not_managed",
            "A Wazuh agent that NeoDesk didn't install is already here. NeoDesk left it as it is."
                .to_owned(),
        );
    }
    if let Some(installed) = before.version {
        if installed > manager.version {
            return (
                "error",
                "agent_newer_than_manager",
                format!(
                    "The agent here ({installed}) is newer than the manager ({}).",
                    manager.version
                ),
            );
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
    let left = |reserve: Duration| {
        timeout
            .saturating_sub(started.elapsed())
            .saturating_sub(reserve)
    };
    let needs_install = !before.installed || before.version.map_or(true, |v| v < package.version);
    if needs_install {
        let budget = left(CONNECT_WAIT);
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
        let fresh = !before.installed;
        if let Err(f) = agent::install(
            &file.path,
            package,
            manager,
            fresh,
            left(CONNECT_WAIT).max(Duration::from_secs(30)),
        ) {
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
    let conf = match std::fs::read(&paths.conf).map(String::from_utf8) {
        Ok(Ok(conf)) => conf,
        _ => {
            return (
                "error",
                "config_failed",
                "The agent's configuration can't be read.".to_owned(),
            )
        }
    };
    match text::with_block(&conf, &block) {
        Ok(None) => {}
        Ok(Some(next)) => {
            if let Err(err) = agent::replace_file(&paths.conf, next.as_bytes(), 0o660) {
                return (
                    "error",
                    "config_failed",
                    format!("The agent's configuration can't be written: {err}"),
                );
            }
            changes.add("config");
        }
        Err(text::Invalid(what)) => {
            return (
                "error",
                "config_failed",
                format!("NeoDesk's block can't be written ({what})."),
            );
        }
    }
    match &job.enrolment {
        Some(enrolment) => match write_keys(&paths, enrolment) {
            Ok(true) => changes.add("keys"),
            Ok(false) => {}
            Err(message) => return ("error", "keys_failed", message),
        },
        None if before.agent_id.is_empty() && !matches!(agent::agent_id(&paths), Ok(Some(_))) => {
            return (
                "error",
                "enrolment_missing",
                "The agent has no key and the job brought none.".to_owned(),
            );
        }
        None => {}
    }
    let running = agent::service(&paths) == agent::Service::Running;
    let restart = changes
        .0
        .iter()
        .any(|c| matches!(*c, "config" | "keys" | "upgraded"));
    if !running || restart {
        if let Err(f) = agent::start(running) {
            return ("error", f.code, f.message);
        }
        changes.add("service");
    }
    let wait = CONNECT_WAIT.min(timeout.saturating_sub(started.elapsed()));
    if !agent::wait_connected(&paths, wait) {
        return (
            "error",
            "not_connected",
            format!(
                "The agent did not connect to {} within {} seconds.",
                manager.address,
                wait.as_secs()
            ),
        );
    }
    let after = agent::read_report(&paths);
    let version = after.version.map(|v| v.to_string()).unwrap_or_default();
    (
        "ok",
        "",
        if changes.0.is_empty() {
            format!(
                "The Wazuh agent {version} is connected (agent {}); nothing changed.",
                after.agent_id
            )
        } else {
            format!(
                "The Wazuh agent {version} is installed and connected (agent {}).",
                after.agent_id
            )
        },
    )
}

/// Writes `client.keys` unless it holds the enrolment's line already.
/// The old contents are compared and wiped, never shown.
fn write_keys(paths: &agent::Paths, enrolment: &job::Enrolment) -> Result<bool, String> {
    let mut line = enrolment
        .keys_line()
        .map_err(|_| "The enrolment is not valid.".to_owned())?;
    let mut old = std::fs::read(&paths.keys).unwrap_or_default();
    let same =
        old == line.as_bytes() || old.strip_suffix(b"\r\n") == line.as_bytes().strip_suffix(b"\n");
    old.iter_mut().for_each(|b| *b = 0);
    if same {
        job::wipe(&mut line);
        return Ok(false);
    }
    let written = agent::replace_file(&paths.keys, line.as_bytes(), 0o640);
    job::wipe(&mut line);
    written
        .map(|_| true)
        .map_err(|err| format!("client.keys can't be written: {}", err.kind()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unprivileged_ensure_changes_nothing_and_says_why() {
        let job = job::parse(&json!({
            "v": 1, "action": "ensure",
            "manager": {"address": "wazuh.example.com", "version": "4.14.11"},
            "packages": [{"os": "linux", "arch": "x86_64", "format": "deb", "version": "4.14.11",
                "url": "https://packages.wazuh.com/x.deb", "sha512": "ab".repeat(64)}],
            "labels": {"neodesk.device_id": "123"},
            "enrolment": {"agent_id": "017", "agent_name": "pc-123", "key": "0f".repeat(32)}
        }))
        .unwrap();
        let (status, result) = execute(5, &job, Duration::from_secs(60), false);
        if cfg!(any(windows, target_os = "linux")) {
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
}
