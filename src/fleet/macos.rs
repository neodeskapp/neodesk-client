//! The session host receives fleet tasks. Only the installed root service
//! runs administrator tasks, after verifying the original server response.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use hbb_common::{
    config::{Config, LocalConfig},
    sodiumoxide::crypto::box_,
    tokio,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    ipc::{self, Data},
    telemetry,
};

use super::{host, run, RUN};

const RECEIPTS: &str = "nd-fleet-root-receipts";
static RECEIPTS_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Envelope {
    sealed: Value,
    response_key: [u8; box_::SECRETKEYBYTES],
}

impl Envelope {
    pub(crate) fn from_heartbeat(sealed: &Value) -> Option<Arc<Self>> {
        Some(Arc::new(Self {
            sealed: sealed.clone(),
            response_key: telemetry::fleet_response_key().ok()?.0,
        }))
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Request {
    command_id: i64,
    envelope: Envelope,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FleetRootRequest")
            .field("command_id", &self.command_id)
            .finish()
    }
}

pub(super) fn execute(
    command_id: i64,
    task: &run::Task,
    envelope: Option<Arc<Envelope>>,
) -> (String, Value) {
    let Some(result) = envelope.and_then(|envelope| {
        request_service(
            Request {
                command_id,
                envelope: (*envelope).clone(),
            },
            task.timeout + Duration::from_secs(45),
        )
    }) else {
        let refusal = run::admin_required();
        return (
            refusal.status.to_owned(),
            run::refusal_result(json!(task.run_id), &refusal),
        );
    };
    result
}

#[tokio::main(flavor = "current_thread")]
async fn request_service(request: Request, timeout: Duration) -> Option<(String, Value)> {
    let mut conn = ipc::connect_service(1000).await.ok()?;
    tokio::time::timeout(
        Duration::from_secs(3),
        conn.send(&Data::FleetRootRun(request)),
    )
    .await
    .ok()?
    .ok()?;
    // The service resolves the peer PID while this socket is open.
    match conn.next_timeout(timeout.as_millis() as u64).await.ok()? {
        Some(Data::FleetRootResult(result)) => result,
        _ => None,
    }
}

pub(crate) async fn run_in_service(request: Request) -> Option<(String, Value)> {
    if !host::is_elevated() || !crate::onboard::is_installed_companion() {
        return None;
    }
    let Envelope {
        sealed,
        response_key,
    } = request.envelope;
    if sealed.get("device_id").and_then(Value::as_str) != Some(Config::get_id().as_str()) {
        return None;
    }
    // The root service checks the signature with its own configured server
    // key. The session host's key can decrypt the response but cannot sign it.
    let response =
        telemetry::open_response_with_key(&sealed, Some(&box_::SecretKey(response_key))).ok()?;
    let command = response
        .get("telemetry_commands")?
        .as_array()?
        .iter()
        .find(|command| {
            command.get("id").and_then(Value::as_i64) == Some(request.command_id)
                && command.get("command").and_then(Value::as_str) == Some(RUN)
        })?;
    let task = run::parse(command.get("args")?).ok()?;
    let expiry = chrono::DateTime::parse_from_rfc3339(command.get("expires_at")?.as_str()?).ok()?;
    if !task.needs_admin() || !record_receipt(request.command_id, expiry.timestamp_millis()) {
        return None;
    }
    tokio::task::spawn_blocking(move || run::execute(&task))
        .await
        .ok()
}

/// Root keeps its own replay record until each signed command expires. A
/// server can include a command in several signed responses before it hears
/// that the device started it.
fn record_receipt(command_id: i64, expires: i64) -> bool {
    let now = chrono::Utc::now().timestamp_millis();
    if expires <= now {
        return false;
    }
    let _lock = RECEIPTS_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let saved = LocalConfig::get_option(RECEIPTS);
    let mut receipts: Vec<(i64, i64)> = if saved.is_empty() {
        Vec::new()
    } else {
        let Ok(value) = serde_json::from_str(&saved) else {
            return false;
        };
        value
    };
    receipts.retain(|(_, expiry)| *expiry > now);
    if receipts.iter().any(|(id, _)| *id == command_id) {
        return false;
    }
    receipts.push((command_id, expires));
    LocalConfig::set_option(RECEIPTS.to_owned(), json!(receipts).to_string());
    true
}
