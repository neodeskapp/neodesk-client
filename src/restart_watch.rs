//! When a device the operator restarted counts as back online, and what the
//! server's answer to "send me an email too" means for the operator.
//!
//! The runner (src/restart_notice.rs) asks the rendezvous server whether
//! the device is online and feeds the answers in here. The device is back
//! once it was reported offline at least once after the restart was sent
//! and then online again: the rendezvous server keeps reporting a device
//! online for about 30 s after it went away, and a Windows device can
//! reconnect for a moment before it really reboots, so "online" alone
//! means nothing. A device still online half an hour after the restart
//! was sent did not restart: the watch ends, so a later loss of its
//! network is not taken for the restart. The server decides the same way
//! for its email.
//!
//! This file uses nothing but std, so its tests also run on their own:
//! `rustc --edition 2021 --test src/restart_watch.rs`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How often the device is asked for at first, and for how long.
pub const FAST_POLL: Duration = Duration::from_secs(5);
pub const FAST_FOR: Duration = Duration::from_secs(10 * 60);
/// How often after that.
pub const SLOW_POLL: Duration = Duration::from_secs(30);
/// How long after the restart was sent the device may take to go offline.
pub const DOWN_WITHIN: Duration = Duration::from_secs(30 * 60);
/// When the watch of a device that went offline gives up without a word.
pub const GIVE_UP: Duration = Duration::from_secs(24 * 60 * 60);

/// One answer of the rendezvous server about the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Online,
    Offline,
    /// The query failed or timed out: no observation.
    Failed,
}

/// What the runner does after an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Ask again after this long.
    Poll(Duration),
    /// Tell the operator the device is back; the watch is over.
    Fire,
    /// The watch is over without a word: it expired, the device stayed
    /// online, or a newer restart of the same device replaced it.
    Stop,
}

/// The watch of one restart.
#[derive(Clone, Debug)]
struct Watch {
    generation: u64,
    started: Instant,
    seen_offline: bool,
}

impl Watch {
    fn interval(&self, now: Instant) -> Duration {
        if now.saturating_duration_since(self.started) < FAST_FOR {
            FAST_POLL
        } else {
            SLOW_POLL
        }
    }
}

/// The watches of the app, one per device id.
#[derive(Default, Debug)]
pub struct Watches {
    next_generation: u64,
    live: HashMap<String, Watch>,
}

impl Watches {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts watching `id` from `now`, the moment the restart was sent,
    /// and replaces a watch of an earlier restart of the same device.
    /// Returns the watch's generation, which the runner passes back with
    /// each answer, and when to ask first.
    pub fn start(&mut self, id: &str, now: Instant) -> (u64, Duration) {
        self.next_generation += 1;
        let watch = Watch {
            generation: self.next_generation,
            started: now,
            seen_offline: false,
        };
        let first = watch.interval(now);
        self.live.insert(id.to_owned(), watch);
        (self.next_generation, first)
    }

    /// Takes the answer `seen` at `now` for the watch `generation` of `id`.
    pub fn observe(&mut self, id: &str, generation: u64, seen: Seen, now: Instant) -> Next {
        let Some(watch) = self.live.get_mut(id) else {
            return Next::Stop;
        };
        if watch.generation != generation {
            return Next::Stop;
        }
        let age = now.saturating_duration_since(watch.started);
        if age >= GIVE_UP || (!watch.seen_offline && age >= DOWN_WITHIN) {
            self.live.remove(id);
            return Next::Stop;
        }
        match seen {
            Seen::Offline => watch.seen_offline = true,
            Seen::Online if watch.seen_offline => {
                self.live.remove(id);
                return Next::Fire;
            }
            Seen::Online | Seen::Failed => {}
        }
        Next::Poll(watch.interval(now))
    }

    /// Whether `id` is watched.
    #[cfg(test)]
    pub fn watching(&self, id: &str) -> bool {
        self.live.contains_key(id)
    }
}

/// What the operator hears about the email they asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailOutcome {
    /// The server sends it: nothing to say.
    Sent,
    /// The account has no email address.
    NoAddress,
    /// The server sends no email.
    MailOff,
    /// The server refused it for this device (403) or the id (400).
    NotAllowed,
    /// The server didn't accept the app's sign-in (401).
    SignInRefused,
    /// No answer, a server without the route (404) or one that failed.
    Unavailable,
    /// The server sends none for a reason this app doesn't know.
    Other,
}

impl MailOutcome {
    /// The outcome of the server's answer: `status` is None when the
    /// request failed; `mail` and `reason` are the fields of a 200 answer,
    /// None when missing or the body is no JSON object.
    pub fn of(status: Option<u16>, mail: Option<bool>, reason: Option<&str>) -> Self {
        match status {
            None => MailOutcome::Unavailable,
            Some(200) => match (mail, reason) {
                (Some(true), _) => MailOutcome::Sent,
                (Some(false), Some("no_address")) => MailOutcome::NoAddress,
                (Some(false), Some("mail_off")) => MailOutcome::MailOff,
                (Some(false), _) => MailOutcome::Other,
                // A 200 that isn't the route's answer: a proxy's page.
                (None, _) => MailOutcome::Unavailable,
            },
            Some(400) | Some(403) => MailOutcome::NotAllowed,
            Some(401) => MailOutcome::SignInRefused,
            Some(_) => MailOutcome::Unavailable,
        }
    }

    /// The language key of the message for the operator, None when there
    /// is nothing to say.
    pub fn message_key(self) -> Option<&'static str> {
        match self {
            MailOutcome::Sent => None,
            MailOutcome::NoAddress => Some("nd-restart-mail-no-address"),
            MailOutcome::MailOff => Some("nd-restart-mail-off"),
            MailOutcome::NotAllowed => Some("nd-restart-mail-not-allowed"),
            MailOutcome::SignInRefused => Some("nd-restart-mail-sign-in"),
            MailOutcome::Unavailable => Some("nd-restart-mail-unavailable"),
            MailOutcome::Other => Some("nd-restart-mail-other"),
        }
    }
}

/// Whether to ask the server for the email: the operator ticked it (the
/// local option is "Y"), the app is signed in and knows its API server.
pub fn wants_mail(option: &str, access_token: &str, api_server: &str) -> bool {
    option == "Y" && !access_token.is_empty() && !api_server.is_empty()
}

/// The address of the request on the API server `api`.
pub fn mail_url(api: &str) -> String {
    format!("{}/api/restart-notice", api.trim_end_matches('/'))
}

/// The name of the device in the notification: the alias, else the host
/// name, with the id in brackets; the id alone when neither is known or
/// the name is the id.
pub fn device_name(id: &str, alias: &str, hostname: &str) -> String {
    let name = [alias.trim(), hostname.trim()]
        .into_iter()
        .find(|n| !n.is_empty())
        .unwrap_or("");
    if name.is_empty() || name == id {
        id.to_owned()
    } else {
        format!("{name} ({id})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "123456789";

    fn at(t0: Instant, secs: u64) -> Instant {
        t0 + Duration::from_secs(secs)
    }

    #[test]
    fn online_alone_never_fires() {
        let t0 = Instant::now();
        let mut w = Watches::new();
        let (g, first) = w.start(ID, t0);
        assert_eq!(first, FAST_POLL);
        for i in 1..100 {
            assert_eq!(w.observe(ID, g, Seen::Online, at(t0, i * 5)), Next::Poll(FAST_POLL));
        }
        assert!(w.watching(ID));
    }

    #[test]
    fn offline_then_online_fires_once() {
        let t0 = Instant::now();
        let mut w = Watches::new();
        let (g, _) = w.start(ID, t0);
        // The rendezvous server still says online for a while.
        assert_eq!(w.observe(ID, g, Seen::Online, at(t0, 5)), Next::Poll(FAST_POLL));
        assert_eq!(w.observe(ID, g, Seen::Offline, at(t0, 40)), Next::Poll(FAST_POLL));
        assert_eq!(w.observe(ID, g, Seen::Offline, at(t0, 45)), Next::Poll(FAST_POLL));
        assert_eq!(w.observe(ID, g, Seen::Online, at(t0, 90)), Next::Fire);
        // The watch is gone: a late answer of the same loop does nothing.
        assert!(!w.watching(ID));
        assert_eq!(w.observe(ID, g, Seen::Online, at(t0, 95)), Next::Stop);
        assert_eq!(w.observe(ID, g, Seen::Offline, at(t0, 100)), Next::Stop);
    }

    #[test]
    fn failed_queries_are_no_observation() {
        let t0 = Instant::now();
        let mut w = Watches::new();
        let (g, _) = w.start(ID, t0);
        // A failed query is not "offline" ...
        assert_eq!(w.observe(ID, g, Seen::Failed, at(t0, 5)), Next::Poll(FAST_POLL));
        assert_eq!(w.observe(ID, g, Seen::Online, at(t0, 10)), Next::Poll(FAST_POLL));
        // ... and not "online" either.
        assert_eq!(w.observe(ID, g, Seen::Offline, at(t0, 40)), Next::Poll(FAST_POLL));
        assert_eq!(w.observe(ID, g, Seen::Failed, at(t0, 45)), Next::Poll(FAST_POLL));
        assert_eq!(w.observe(ID, g, Seen::Online, at(t0, 50)), Next::Fire);
    }

    #[test]
    fn a_second_restart_replaces_the_watch() {
        let t0 = Instant::now();
        let mut w = Watches::new();
        let (old, _) = w.start(ID, t0);
        assert_eq!(w.observe(ID, old, Seen::Offline, at(t0, 40)), Next::Poll(FAST_POLL));
        let (new, _) = w.start(ID, at(t0, 60));
        assert_ne!(old, new);
        // The old loop stops at its next answer, whatever it is.
        assert_eq!(w.observe(ID, old, Seen::Online, at(t0, 65)), Next::Stop);
        // The new watch starts over: the offline seen before doesn't count.
        assert_eq!(w.observe(ID, new, Seen::Online, at(t0, 65)), Next::Poll(FAST_POLL));
        assert_eq!(w.observe(ID, new, Seen::Offline, at(t0, 100)), Next::Poll(FAST_POLL));
        assert_eq!(w.observe(ID, new, Seen::Online, at(t0, 130)), Next::Fire);
    }

    #[test]
    fn other_devices_keep_their_own_watch() {
        let t0 = Instant::now();
        let mut w = Watches::new();
        let (a, _) = w.start("111", t0);
        let (b, _) = w.start("222", t0);
        assert_eq!(w.observe("111", a, Seen::Offline, at(t0, 40)), Next::Poll(FAST_POLL));
        assert_eq!(w.observe("222", b, Seen::Online, at(t0, 45)), Next::Poll(FAST_POLL));
        assert_eq!(w.observe("111", a, Seen::Online, at(t0, 50)), Next::Fire);
        assert!(w.watching("222"));
    }

    #[test]
    fn the_interval_slows_down_after_ten_minutes() {
        let t0 = Instant::now();
        let mut w = Watches::new();
        let (g, _) = w.start(ID, t0);
        assert_eq!(w.observe(ID, g, Seen::Online, at(t0, 599)), Next::Poll(FAST_POLL));
        assert_eq!(w.observe(ID, g, Seen::Online, at(t0, 600)), Next::Poll(SLOW_POLL));
        assert_eq!(w.observe(ID, g, Seen::Offline, at(t0, 700)), Next::Poll(SLOW_POLL));
        assert_eq!(w.observe(ID, g, Seen::Failed, at(t0, 3600)), Next::Poll(SLOW_POLL));
    }

    #[test]
    fn a_device_that_stays_online_ends_the_watch() {
        let t0 = Instant::now();
        let within = DOWN_WITHIN.as_secs();
        let mut w = Watches::new();
        let (g, _) = w.start(ID, t0);
        assert_eq!(w.observe(ID, g, Seen::Online, at(t0, within - 1)), Next::Poll(SLOW_POLL));
        // Still online after half an hour: it did not restart. Going
        // offline and coming back later says nothing about the restart.
        assert_eq!(w.observe(ID, g, Seen::Offline, at(t0, within)), Next::Stop);
        assert!(!w.watching(ID));
        assert_eq!(w.observe(ID, g, Seen::Online, at(t0, within + 60)), Next::Stop);

        // One that went offline in time is waited for long after.
        let (g, _) = w.start(ID, t0);
        assert_eq!(w.observe(ID, g, Seen::Offline, at(t0, within - 1)), Next::Poll(SLOW_POLL));
        assert_eq!(w.observe(ID, g, Seen::Offline, at(t0, within * 4)), Next::Poll(SLOW_POLL));
        assert_eq!(w.observe(ID, g, Seen::Online, at(t0, within * 5)), Next::Fire);
    }

    #[test]
    fn the_watch_gives_up_after_a_day() {
        let t0 = Instant::now();
        let mut w = Watches::new();
        let (g, _) = w.start(ID, t0);
        assert_eq!(w.observe(ID, g, Seen::Offline, at(t0, 40)), Next::Poll(FAST_POLL));
        let day = GIVE_UP.as_secs();
        assert_eq!(w.observe(ID, g, Seen::Offline, at(t0, day - 1)), Next::Poll(SLOW_POLL));
        // Back only after a day: too late, nothing is said.
        assert_eq!(w.observe(ID, g, Seen::Online, at(t0, day)), Next::Stop);
        assert!(!w.watching(ID));
    }

    #[test]
    fn each_answer_maps_to_its_message() {
        use MailOutcome::*;
        let cases: &[(Option<u16>, Option<bool>, Option<&str>, MailOutcome)] = &[
            (Some(200), Some(true), None, Sent),
            (Some(200), Some(false), Some("no_address"), NoAddress),
            (Some(200), Some(false), Some("mail_off"), MailOff),
            (Some(200), Some(false), Some("something_new"), Other),
            (Some(200), Some(false), None, Other),
            (Some(200), None, None, Unavailable),
            (Some(400), None, None, NotAllowed),
            (Some(401), None, None, SignInRefused),
            (Some(403), None, None, NotAllowed),
            (Some(404), None, None, Unavailable),
            (Some(502), None, None, Unavailable),
            (None, None, None, Unavailable),
        ];
        for &(status, mail, reason, want) in cases {
            assert_eq!(MailOutcome::of(status, mail, reason), want, "{status:?} {mail:?} {reason:?}");
        }
        assert_eq!(Sent.message_key(), None);
        let keys: Vec<_> = [NoAddress, MailOff, NotAllowed, SignInRefused, Unavailable, Other]
            .iter()
            .map(|o| o.message_key().unwrap())
            .collect();
        let mut unique = keys.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), keys.len(), "every reason has its own message");
    }

    #[test]
    fn the_mail_is_asked_for_only_when_ticked_and_signed_in() {
        assert!(wants_mail("Y", "token", "https://desk.example.com"));
        assert!(!wants_mail("", "token", "https://desk.example.com"));
        assert!(!wants_mail("N", "token", "https://desk.example.com"));
        assert!(!wants_mail("Y", "", "https://desk.example.com"));
        assert!(!wants_mail("Y", "token", ""));
        assert_eq!(
            mail_url("https://desk.example.com/"),
            "https://desk.example.com/api/restart-notice"
        );
        assert_eq!(
            mail_url("https://desk.example.com"),
            "https://desk.example.com/api/restart-notice"
        );
    }

    #[test]
    fn the_device_is_named_by_alias_then_host_name() {
        assert_eq!(device_name(ID, "Reception", "PC-17"), "Reception (123456789)");
        assert_eq!(device_name(ID, "", "PC-17"), "PC-17 (123456789)");
        assert_eq!(device_name(ID, "  ", ""), ID);
        assert_eq!(device_name(ID, "", ID), ID);
    }
}
