//! Telling the server about a session this computer refused because it must
//! be recorded and the recording can't start (`POST /api/record?type=refused`,
//! see [`super::recording_rule`]). The server writes `recording_unavailable`
//! to the audit log under the rule "always", as for the browser's refusal.
//!
//! - One report per refused session, sent beside the refusal: the caller
//!   gets the refusal without waiting for it.
//! - A caller that keeps trying while the server can't be reached doesn't
//!   turn into a stream of requests: one report at a time, and none for a
//!   minute after one failed.
//!
//! This file uses nothing but std, so its tests also run on their own:
//! `rustc --edition 2021 --test src/hbbs_http/refusal_report.rs`.

use std::time::{Duration, Instant};

/// How long no report goes out after one failed.
pub const PAUSE_AFTER_FAILURE: Duration = Duration::from_secs(60);

/// The path and query of the report; `reason` is the code of the rule
/// answer (`recording_storage_full`), left out when it isn't one.
pub fn path(reason: &str) -> String {
    if is_code(reason) {
        format!("/api/record?type=refused&reason={reason}")
    } else {
        "/api/record?type=refused".to_owned()
    }
}

/// A refusal code as the server writes it: `recording_` and lower-case
/// letters or `_`, at most 64 characters.
fn is_code(s: &str) -> bool {
    s.starts_with("recording_")
        && s.len() <= 64
        && s.chars().all(|c| c.is_ascii_lowercase() || c == '_')
}

/// Whether a report may go out now.
#[derive(Debug, Default)]
pub struct Gate {
    sending: bool,
    failed_at: Option<Instant>,
}

impl Gate {
    /// Takes the gate for one report; false while another one is on its
    /// way, or within [`PAUSE_AFTER_FAILURE`] of a failed one.
    pub fn open(&mut self, now: Instant) -> bool {
        if self.sending {
            return false;
        }
        if let Some(at) = self.failed_at {
            if now.saturating_duration_since(at) < PAUSE_AFTER_FAILURE {
                return false;
            }
        }
        self.sending = true;
        true
    }

    /// The report taken with [`Gate::open`] is done.
    pub fn close(&mut self, delivered: bool, now: Instant) {
        self.sending = false;
        self.failed_at = if delivered { None } else { Some(now) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_goes_along_only_when_it_is_a_code() {
        assert_eq!(
            path("recording_storage_full"),
            "/api/record?type=refused&reason=recording_storage_full"
        );
        assert_eq!(path(""), "/api/record?type=refused");
        assert_eq!(path("recording_x&type=new"), "/api/record?type=refused");
        assert_eq!(path("storage_full"), "/api/record?type=refused");
        assert_eq!(path(&format!("recording_{}", "a".repeat(60))), "/api/record?type=refused");
    }

    #[test]
    fn every_refused_session_is_reported_while_the_server_answers() {
        let mut gate = Gate::default();
        let t = Instant::now();
        for i in 0..5 {
            let now = t + Duration::from_secs(i);
            assert!(gate.open(now), "refusal {i}");
            gate.close(true, now);
        }
    }

    #[test]
    fn one_report_at_a_time() {
        let mut gate = Gate::default();
        let t = Instant::now();
        assert!(gate.open(t));
        assert!(!gate.open(t + Duration::from_secs(1)));
        gate.close(true, t + Duration::from_secs(2));
        assert!(gate.open(t + Duration::from_secs(2)));
    }

    #[test]
    fn an_unreachable_server_gets_no_report_for_a_minute() {
        let mut gate = Gate::default();
        let t = Instant::now();
        assert!(gate.open(t));
        gate.close(false, t + Duration::from_secs(5));
        for s in [5, 6, 30, 64] {
            assert!(!gate.open(t + Duration::from_secs(s)), "{s} s");
        }
        assert!(gate.open(t + Duration::from_secs(65)));
        gate.close(true, t + Duration::from_secs(66));
        assert!(gate.open(t + Duration::from_secs(67)));
    }
}
