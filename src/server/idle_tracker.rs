//! Decides when a controlled connection reports an idle stretch to the api server, so
//! billing can leave out time without remote input. The connection feeds it remote
//! activity and its one-second timer; posting the reports is the connection's job.

use hbb_common::tokio::time::{Duration, Instant};

/// A connection counts as idle after this long without remote activity.
pub const IDLE_THRESHOLD: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleReport {
    /// The connection just crossed the threshold; seconds since the last activity.
    Idle { idle_seconds: u64 },
    /// First activity after an `Idle` report; length of the whole idle stretch.
    Active { idle_seconds: u64 },
}

impl IdleReport {
    pub fn state(&self) -> &'static str {
        match self {
            IdleReport::Idle { .. } => "idle",
            IdleReport::Active { .. } => "active",
        }
    }

    pub fn idle_seconds(&self) -> u64 {
        match self {
            IdleReport::Idle { idle_seconds } | IdleReport::Active { idle_seconds } => {
                *idle_seconds
            }
        }
    }
}

#[derive(Debug)]
pub struct IdleTracker {
    threshold: Duration,
    last_activity: Instant,
    idle_reported: bool,
}

impl IdleTracker {
    pub fn new(now: Instant) -> Self {
        Self::with_threshold(now, IDLE_THRESHOLD)
    }

    pub fn with_threshold(now: Instant, threshold: Duration) -> Self {
        Self {
            threshold,
            last_activity: now,
            idle_reported: false,
        }
    }

    /// Remote activity happened. Ends a reported idle stretch.
    pub fn on_activity(&mut self, now: Instant) -> Option<IdleReport> {
        let report = if self.idle_reported {
            Some(IdleReport::Active {
                idle_seconds: now.saturating_duration_since(self.last_activity).as_secs(),
            })
        } else {
            None
        };
        self.last_activity = now;
        self.idle_reported = false;
        report
    }

    /// Periodic check. Reports once per stretch, when it reaches the threshold.
    pub fn on_tick(&mut self, now: Instant) -> Option<IdleReport> {
        if self.idle_reported {
            return None;
        }
        let idle = now.saturating_duration_since(self.last_activity);
        if idle < self.threshold {
            return None;
        }
        self.idle_reported = true;
        Some(IdleReport::Idle {
            idle_seconds: idle.as_secs(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn no_report_before_threshold() {
        let t0 = Instant::now();
        let mut t = IdleTracker::new(t0);
        assert_eq!(t.on_tick(t0 + secs(59)), None);
        assert_eq!(t.on_activity(t0 + secs(59)), None);
        // The stretch restarts at the activity, so 60 s after start is not idle yet.
        assert_eq!(t.on_tick(t0 + secs(60)), None);
        assert_eq!(t.on_tick(t0 + secs(118)), None);
    }

    #[test]
    fn idle_reported_once_at_threshold() {
        let t0 = Instant::now();
        let mut t = IdleTracker::new(t0);
        assert_eq!(
            t.on_tick(t0 + secs(60)),
            Some(IdleReport::Idle { idle_seconds: 60 })
        );
        assert_eq!(t.on_tick(t0 + secs(61)), None);
        assert_eq!(t.on_tick(t0 + secs(600)), None);
    }

    #[test]
    fn idle_seconds_counts_from_last_activity() {
        let t0 = Instant::now();
        let mut t = IdleTracker::new(t0);
        t.on_activity(t0 + secs(30));
        // A late tick reports the real idle time, not the threshold.
        assert_eq!(
            t.on_tick(t0 + secs(95)),
            Some(IdleReport::Idle { idle_seconds: 65 })
        );
    }

    #[test]
    fn active_reports_whole_stretch() {
        let t0 = Instant::now();
        let mut t = IdleTracker::new(t0);
        t.on_activity(t0 + secs(10));
        assert!(t.on_tick(t0 + secs(70)).is_some());
        assert_eq!(
            t.on_activity(t0 + secs(10 + 15 * 60)),
            Some(IdleReport::Active {
                idle_seconds: 15 * 60
            })
        );
        // Only the first activity after the idle report ends the stretch.
        assert_eq!(t.on_activity(t0 + secs(10 + 15 * 60 + 1)), None);
    }

    #[test]
    fn next_stretch_needs_full_threshold_again() {
        let t0 = Instant::now();
        let mut t = IdleTracker::new(t0);
        assert!(t.on_tick(t0 + secs(60)).is_some());
        assert!(t.on_activity(t0 + secs(100)).is_some());
        assert_eq!(t.on_tick(t0 + secs(159)), None);
        assert_eq!(
            t.on_tick(t0 + secs(160)),
            Some(IdleReport::Idle { idle_seconds: 60 })
        );
    }

    #[test]
    fn report_fields() {
        let idle = IdleReport::Idle { idle_seconds: 61 };
        let active = IdleReport::Active { idle_seconds: 900 };
        assert_eq!((idle.state(), idle.idle_seconds()), ("idle", 61));
        assert_eq!((active.state(), active.idle_seconds()), ("active", 900));
    }
}
