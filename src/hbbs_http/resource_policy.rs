//! The server's resource control rules for this computer
//! (neodeskapp/neodesk#481): `GET {api}/api/nd/resource-policy` with the
//! device token, at start and then every five minutes in the sync loop,
//! applied by crate::resource_control, and the outcome per kind sent back
//! with `POST {api}/api/nd/resource-policy/report` whenever it differs
//! from the last report this process sent.
//!
//! The same processes read these rules as the device policy
//! (neodesk::policy_reader): the Companion and NeoDesk Headless with a
//! device token, the full desktop app from an HTTPS server only. A process
//! that no longer reads them (no token, no server) puts back what earlier
//! rules changed. A server without the route (404) or no answer changes
//! nothing.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use hbb_common::{config::Config, lazy_static, log, tokio};
use serde_json::Value;

use super::{create_http_client_async_with_url, enrollment};
use crate::resource_control::{self, Policy};

lazy_static::lazy_static! {
    static ref LAST_POLL: Mutex<Option<Instant>> = Mutex::new(None);
    /// The body of the last report the server took
    static ref LAST_REPORT: Mutex<Option<Value>> = Mutex::new(None);
}

/// How often the sync loop reads the rules.
const POLL_INTERVAL: Duration = Duration::from_secs(300);
const TIMEOUT: Duration = Duration::from_secs(15);

/// Whether the sync loop reads the rules now: the first time in this
/// process, then every POLL_INTERVAL.
fn due(last: Option<Instant>) -> bool {
    last.map_or(true, |t| t.elapsed() >= POLL_INTERVAL)
}

/// Whether a report goes out: the server hasn't taken this one yet.
pub(crate) fn report_due(last: Option<&Value>, body: &Value) -> bool {
    last != Some(body)
}

/// Applies the rules on a thread that may wait for the system.
async fn apply(policy: Policy) -> Option<Value> {
    tokio::task::spawn_blocking(move || resource_control::run(&policy))
    .await
    .map_err(|err| log::warn!("resource rules not applied: {err}"))
    .ok()
}

/// The sync loop's turn.
pub async fn sync() {
    if crate::onboard::is_quick_support() {
        return;
    }
    {
        let mut last = LAST_POLL.lock().unwrap();
        if !due(*last) {
            return;
        }
        *last = Some(Instant::now());
    }
    let companion = crate::onboard::is_companion();
    let base = crate::get_api_server(
        Config::get_option("api-server"),
        Config::get_option("custom-rendezvous-server"),
    )
    .trim_end_matches('/')
    .to_owned();
    let device_id = Config::get_id();
    let stored = enrollment::StoredToken::load();
    let token = (!base.is_empty() && !device_id.is_empty())
        .then(|| stored.usable_for(&device_id, &base).map(str::to_owned))
        .flatten();
    let reads = super::neodesk::policy_reader(
        companion || crate::headless::ENABLED,
        &base,
        token.is_some(),
    );
    let Some(token) = token.filter(|_| reads) else {
        // No server sends rules any more: what earlier rules changed goes
        apply(Policy::default()).await;
        *LAST_REPORT.lock().unwrap() = None;
        return;
    };
    let url = format!("{base}/api/nd/resource-policy");
    let client = create_http_client_async_with_url(&url).await;
    let resp = match client
        .get(&url)
        .header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"))
        .header("X-Device-Id", &device_id)
        .timeout(TIMEOUT)
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(err) => {
            log::debug!("resource rules skipped: {err}");
            return;
        }
    };
    if !resp.status().is_success() {
        log::debug!("resource rules HTTP {}", resp.status());
        return;
    }
    let Some(policy) = resp
        .json::<Value>()
        .await
        .ok()
        .as_ref()
        .and_then(Policy::from_answer)
    else {
        log::debug!("resource rules unreadable");
        return;
    };
    let Some(body) = apply(policy).await else {
        return;
    };
    if !report_due(LAST_REPORT.lock().unwrap().as_ref(), &body) {
        return;
    }
    let url = format!("{base}/api/nd/resource-policy/report");
    match client
        .post(&url)
        .header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"))
        .header("X-Device-Id", &device_id)
        .json(&body)
        .timeout(TIMEOUT)
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            log::info!("resource rules reported: {body}");
            *LAST_REPORT.lock().unwrap() = Some(body);
        }
        Ok(resp) => log::debug!("resource report HTTP {}", resp.status()),
        Err(err) => log::debug!("resource report skipped: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_rules_are_read_at_start_and_every_five_minutes() {
        assert!(due(None));
        assert!(!due(Some(Instant::now())));
        assert!(due(Instant::now().checked_sub(POLL_INTERVAL)));
    }

    #[test]
    fn a_report_goes_out_when_it_differs_from_the_last_one_taken() {
        let body = json!({"updated_at": "t1", "kinds": {"usb": {"state": "compliant"}}});
        assert!(report_due(None, &body));
        assert!(!report_due(Some(&body), &body));
        let newer = json!({"updated_at": "t2", "kinds": {"usb": {"state": "compliant"}}});
        assert!(report_due(Some(&body), &newer));
    }
}
