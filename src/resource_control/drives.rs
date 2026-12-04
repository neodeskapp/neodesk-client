//! The log switches of the drive rules (neodeskapp/neodesk#710): with
//! **Log USB storage** on, the device reports each USB drive that is
//! plugged in; with **Log disc drive use** on, each disc that goes into a
//! disc drive. Each report says whether the rule lets the drive be used.
//!
//! The process that applies the rules looks at the drives every few
//! seconds (each system's part lists them) and sends what is new with
//! `POST /api/nd/resource-policy/events`. Drives it has seen are kept
//! across restarts, so a drive left in is reported once, not at each
//! start; one that goes and comes back is reported again.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::{Outcome, Policy, COMPLIANT};

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(windows)]
pub mod windows;

/// How often the drives are listed
pub const LOOK_EVERY: Duration = Duration::from_secs(5);
/// Events kept while the server can't be reached; older ones go first
pub const MAX_PENDING: usize = 200;
/// Events in one request
pub const MAX_BATCH: usize = 50;
const MAX_LABEL: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// USB storage
    Usb,
    /// A disc in a disc drive
    Disc,
}

impl Kind {
    /// The kind of rule it belongs to
    pub fn rule(self) -> &'static str {
        match self {
            Kind::Usb => "usb",
            Kind::Disc => "optical",
        }
    }
}

/// A drive the system shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    pub kind: Kind,
    /// What tells this drive from others while it stays plugged in
    pub key: String,
    pub vendor_id: Option<u16>,
    pub product_id: Option<u16>,
    pub label: String,
}

impl Drive {
    fn id(&self) -> String {
        format!("{}:{}", self.kind.rule(), self.key)
    }
}

/// What the rules say about drives: whether each kind is logged and what
/// the rule lets through, as the computer follows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Logging {
    pub usb: bool,
    pub optical: bool,
    /// The USB rule is followed and blocks USB storage
    pub usb_blocked: bool,
    /// The USB rule is followed and lets only these in (vendor, product)
    pub usb_listed: Option<Vec<(u16, u16)>>,
    /// The optical rule is followed and blocks disc drives
    pub optical_blocked: bool,
}

impl Logging {
    /// The log switches of `policy`, and what its rules do as `outcomes`
    /// (the report) say the computer follows them. A kind without a rule
    /// is not logged.
    pub fn of(policy: &Policy, outcomes: &std::collections::BTreeMap<String, Outcome>) -> Self {
        let rule = |kind: &str| policy.rules.get(kind).filter(|r| r.is_object());
        let logged = |kind: &str| {
            rule(kind)
                .and_then(|r| r.get("audit_log"))
                .and_then(Value::as_bool)
                // The server's rules log by default
                .unwrap_or(rule(kind).is_some())
        };
        let followed =
            |kind: &str| outcomes.get(kind).map_or(false, |o| o.state == COMPLIANT);
        let text = |kind: &str, field: &str| {
            rule(kind)
                .and_then(|r| r.get(field))
                .and_then(Value::as_str)
                .unwrap_or("allowed")
                .to_owned()
        };
        let usb = text("usb", "storage_policy");
        let listed = (usb == "whitelist" && followed("usb")).then(|| {
            rule("usb")
                .and_then(|r| r.get("whitelist"))
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|e| super::usb_id(e.as_str()?))
                        .collect()
                })
                .unwrap_or_default()
        });
        Self {
            usb: logged("usb"),
            optical: logged("optical"),
            usb_blocked: usb == "blocked" && followed("usb"),
            usb_listed: listed,
            optical_blocked: text("optical", "policy") == "blocked" && followed("optical"),
        }
    }

    pub fn logs(&self, kind: Kind) -> bool {
        match kind {
            Kind::Usb => self.usb,
            Kind::Disc => self.optical,
        }
    }

    /// "allowed" or "blocked", as the rule treats the drive
    pub fn result(&self, drive: &Drive) -> &'static str {
        let blocked = match drive.kind {
            Kind::Usb => {
                self.usb_blocked
                    || self.usb_listed.as_ref().map_or(false, |list| {
                        match (drive.vendor_id, drive.product_id) {
                            (Some(v), Some(p)) => !list.contains(&(v, p)),
                            _ => true,
                        }
                    })
            }
            Kind::Disc => self.optical_blocked,
        };
        if blocked {
            "blocked"
        } else {
            "allowed"
        }
    }
}

/// The report of a drive, as the server takes it.
pub fn event(drive: &Drive, result: &str, seen_at: &str) -> Value {
    let hex = |id: Option<u16>| id.map(|id| format!("{id:04x}")).unwrap_or_default();
    let label: String = drive
        .label
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(MAX_LABEL)
        .collect();
    json!({
        "kind": drive.kind.rule(),
        "vendor_id": hex(drive.vendor_id),
        "product_id": hex(drive.product_id),
        "label": label.trim(),
        "result": result,
        "seen_at": seen_at,
    })
}

/// What the watcher keeps between looks.
#[derive(Debug, Default, PartialEq)]
pub struct Watch {
    /// The drives seen at the last look; None before the first look of
    /// a process that has nothing saved
    pub known: Option<Vec<String>>,
    /// Reports not sent yet
    pub pending: Vec<Value>,
}

impl Watch {
    /// Takes a look at `now`: drives that are new and logged go to
    /// pending. The first look of a process remembers what is there
    /// without reporting it only when nothing was saved before. Returns
    /// whether `known` changed.
    pub fn look(&mut self, now: &[Drive], logging: &Logging, seen_at: &str) -> bool {
        let ids: Vec<String> = now
            .iter()
            .filter(|d| logging.logs(d.kind))
            .map(Drive::id)
            .collect();
        if let Some(known) = &self.known {
            for drive in now.iter().filter(|d| logging.logs(d.kind)) {
                if !known.contains(&drive.id()) {
                    self.pending
                        .push(event(drive, logging.result(drive), seen_at));
                }
            }
        }
        let excess = self.pending.len().saturating_sub(MAX_PENDING);
        self.pending.drain(..excess);
        let changed = self.known.as_ref() != Some(&ids);
        self.known = Some(ids);
        changed
    }

    /// The reports to send now.
    pub fn batch(&self) -> Vec<Value> {
        self.pending.iter().take(MAX_BATCH).cloned().collect()
    }

    /// The server took the first `n` reports.
    pub fn sent(&mut self, n: usize) {
        self.pending.drain(..n.min(self.pending.len()));
    }
}

/// The body of POST /api/nd/resource-policy/events.
pub fn body(events: &[Value]) -> Value {
    json!({ "events": events })
}

/// The watcher of this process: the rules' log switches as the last
/// policy read set them, and what was seen.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod host {
    use std::sync::Mutex;

    use hbb_common::log;

    use super::*;

    struct Host {
        logging: Logging,
        watch: Watch,
        looked_at: Option<Instant>,
        loaded: bool,
    }

    static HOST: Mutex<Option<Host>> = Mutex::new(None);

    fn scan() -> Result<Vec<Drive>, String> {
        #[cfg(windows)]
        return super::windows::scan();
        #[cfg(target_os = "linux")]
        return super::linux::scan(std::path::Path::new("/"));
        #[cfg(target_os = "macos")]
        return super::macos::scan();
    }

    #[cfg(windows)]
    fn load() -> Option<Vec<String>> {
        use winreg::{enums::*, RegKey};
        let key = format!(r"SOFTWARE\{}\ResourceControl", crate::get_app_name());
        let text: String = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey_with_flags(&key, KEY_READ | KEY_WOW64_64KEY)
            .and_then(|key| key.get_value("Drives"))
            .ok()?;
        serde_json::from_str(&text).ok()
    }

    #[cfg(windows)]
    fn save(known: Option<&Vec<String>>) -> Result<(), String> {
        use winreg::{enums::*, RegKey};
        let key = format!(r"SOFTWARE\{}\ResourceControl", crate::get_app_name());
        let root = RegKey::predef(HKEY_LOCAL_MACHINE);
        match known {
            None => match root
                .open_subkey_with_flags(&key, KEY_SET_VALUE | KEY_WOW64_64KEY)
                .and_then(|key| key.delete_value("Drives"))
            {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.to_string()),
                _ => Ok(()),
            },
            Some(known) => root
                .create_subkey_with_flags(&key, KEY_READ | KEY_SET_VALUE | KEY_WOW64_64KEY)
                .and_then(|(key, _)| key.set_value("Drives", &json!(known).to_string()))
                .map_err(|err| err.to_string()),
        }
    }

    #[cfg(not(windows))]
    fn path() -> std::path::PathBuf {
        hbb_common::config::Config::file().with_file_name("resource-drives.json")
    }

    #[cfg(not(windows))]
    fn load() -> Option<Vec<String>> {
        serde_json::from_slice(&std::fs::read(path()).ok()?).ok()
    }

    #[cfg(not(windows))]
    fn save(known: Option<&Vec<String>>) -> Result<(), String> {
        match known {
            None => match std::fs::remove_file(path()) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.to_string()),
                _ => Ok(()),
            },
            Some(known) => std::fs::write(path(), json!(known).to_string())
                .map_err(|err| err.to_string()),
        }
    }

    fn with_host<T>(f: impl FnOnce(&mut Host) -> T) -> T {
        let mut host = HOST.lock().unwrap_or_else(|err| err.into_inner());
        let host = host.get_or_insert_with(|| Host {
            logging: Logging::default(),
            watch: Watch::default(),
            looked_at: None,
            loaded: false,
        });
        f(host)
    }

    /// The log switches of the policy just applied, with its report.
    pub fn set_rules(policy: &Policy, outcomes: &std::collections::BTreeMap<String, Outcome>) {
        let logging = Logging::of(policy, outcomes);
        with_host(|host| {
            if !(logging.usb || logging.optical) && host.watch.known.is_some() {
                // Nothing is logged: forget the drives, so turning a
                // switch on reports the ones that are there then
                host.watch.known = None;
                if let Err(err) = save(None) {
                    log::warn!("resource control: the drive list could not be removed: {err}");
                }
            }
            host.logging = logging;
        });
    }

    /// Looks at the drives when it is time and answers the reports to
    /// send. Blocking: off the async loop.
    pub fn due() -> Vec<Value> {
        with_host(|host| {
            if !(host.logging.usb || host.logging.optical) {
                host.watch.pending.clear();
                return vec![];
            }
            if host.looked_at.map_or(true, |at| at.elapsed() >= LOOK_EVERY) {
                host.looked_at = Some(Instant::now());
                if !host.loaded {
                    host.loaded = true;
                    host.watch.known = load();
                }
                match scan() {
                    Ok(now) => {
                        let seen_at = chrono::Utc::now()
                            .format("%Y-%m-%dT%H:%M:%SZ")
                            .to_string();
                        if host.watch.look(&now, &host.logging, &seen_at) {
                            if let Err(err) = save(host.watch.known.as_ref()) {
                                log::warn!("resource control: the drive list could not be saved: {err}");
                            }
                        }
                    }
                    Err(err) => log::debug!("resource control: drives not listed: {err}"),
                }
            }
            host.watch.batch()
        })
    }

    /// The server took the first `n` reports of due().
    pub fn sent(n: usize) {
        with_host(|host| host.watch.sent(n));
    }
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub use host::{due, sent, set_rules};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn stick(key: &str, vendor: u16, product: u16) -> Drive {
        Drive {
            kind: Kind::Usb,
            key: key.into(),
            vendor_id: Some(vendor),
            product_id: Some(product),
            label: "SanDisk Ultra".into(),
        }
    }

    fn disc() -> Drive {
        Drive {
            kind: Kind::Disc,
            key: "sr0".into(),
            vendor_id: None,
            product_id: None,
            label: "HOLIDAY_2026".into(),
        }
    }

    fn policy(rules: Value) -> Policy {
        Policy::from_answer(&json!({"policy": rules, "updated_at": "t"})).unwrap()
    }

    fn followed(kinds: &[&str]) -> BTreeMap<String, Outcome> {
        kinds
            .iter()
            .map(|k| (k.to_string(), Outcome::new(COMPLIANT, "")))
            .collect()
    }

    #[test]
    fn the_log_switches_and_what_the_rules_let_through_are_read() {
        let p = policy(json!({
            "usb": {"storage_policy": "whitelist", "whitelist": ["0781:5583"], "audit_log": true},
            "optical": {"policy": "blocked", "audit_log": false}
        }));
        let logging = Logging::of(&p, &followed(&["usb", "optical"]));
        assert!(logging.usb && !logging.optical);
        assert_eq!(logging.result(&stick("a", 0x0781, 0x5583)), "allowed");
        assert_eq!(logging.result(&stick("b", 0x0951, 0x1666)), "blocked");
        assert_eq!(logging.result(&disc()), "blocked");
        // A rule the computer doesn't follow blocks nothing
        let logging = Logging::of(&p, &BTreeMap::new());
        assert_eq!(logging.result(&stick("b", 0x0951, 0x1666)), "allowed");
        assert_eq!(logging.result(&disc()), "allowed");
        let blocked = policy(json!({"usb": {"storage_policy": "blocked"}}));
        let stick_b = stick("b", 0x0951, 0x1666);
        assert_eq!(Logging::of(&blocked, &followed(&["usb"])).result(&stick_b), "blocked");
        // Refused (the system runs from a USB drive): not blocked
        assert_eq!(Logging::of(&blocked, &BTreeMap::new()).result(&stick_b), "allowed");
        // A rule without the switch logs (the server's default); no rule
        // logs nothing
        let logging = Logging::of(&policy(json!({"usb": {"storage_policy": "allowed"}})), &BTreeMap::new());
        assert!(logging.usb && !logging.optical);
        let logging = Logging::of(&Policy::default(), &BTreeMap::new());
        assert_eq!(logging, Logging::default());
    }

    #[test]
    fn new_drives_are_reported_once_and_again_after_they_went() {
        let logging = Logging {
            usb: true,
            optical: true,
            usb_blocked: true,
            ..Logging::default()
        };
        let mut watch = Watch {
            known: Some(vec![]),
            ..Watch::default()
        };
        assert!(watch.look(&[stick("a", 0x0781, 0x5583)], &logging, "t1"));
        assert_eq!(
            watch.pending,
            vec![json!({"kind": "usb", "vendor_id": "0781", "product_id": "5583", "label": "SanDisk Ultra", "result": "blocked", "seen_at": "t1"})]
        );
        // Still there: nothing new
        assert!(!watch.look(&[stick("a", 0x0781, 0x5583)], &logging, "t2"));
        assert_eq!(watch.pending.len(), 1);
        // A disc goes in
        watch.look(&[stick("a", 0x0781, 0x5583), disc()], &logging, "t3");
        assert_eq!(watch.pending[1]["kind"], "optical");
        assert_eq!(watch.pending[1]["vendor_id"], "");
        // The stick goes and comes back
        watch.look(&[disc()], &logging, "t4");
        watch.look(&[disc(), stick("a", 0x0781, 0x5583)], &logging, "t5");
        assert_eq!(watch.pending.len(), 3);
        assert_eq!(watch.pending[2]["seen_at"], "t5");
        watch.sent(2);
        assert_eq!(watch.batch().len(), 1);
    }

    #[test]
    fn drives_there_at_the_first_look_with_nothing_saved_are_not_reported() {
        let logging = Logging {
            usb: true,
            ..Logging::default()
        };
        let mut watch = Watch::default();
        watch.look(&[stick("a", 1, 2)], &logging, "t1");
        assert!(watch.pending.is_empty());
        watch.look(&[stick("a", 1, 2), stick("b", 1, 3)], &logging, "t2");
        assert_eq!(watch.pending.len(), 1);
    }

    #[test]
    fn kinds_without_the_switch_are_not_reported() {
        let logging = Logging {
            optical: true,
            ..Logging::default()
        };
        let mut watch = Watch {
            known: Some(vec![]),
            ..Watch::default()
        };
        watch.look(&[stick("a", 1, 2), disc()], &logging, "t1");
        assert_eq!(watch.pending.len(), 1);
        assert_eq!(watch.pending[0]["kind"], "optical");
    }

    #[test]
    fn the_queue_keeps_the_newest_reports_and_labels_stay_short() {
        let logging = Logging {
            usb: true,
            ..Logging::default()
        };
        let mut watch = Watch {
            known: Some(vec![]),
            ..Watch::default()
        };
        let many: Vec<Drive> = (0..MAX_PENDING + 5)
            .map(|i| stick(&i.to_string(), 1, 2))
            .collect();
        watch.look(&many, &logging, "t");
        assert_eq!(watch.pending.len(), MAX_PENDING);
        assert_eq!(watch.batch().len(), MAX_BATCH);
        let mut long = stick("x", 1, 2);
        long.label = format!("a\nb{}", "c".repeat(300));
        let e = event(&long, "allowed", "t");
        assert_eq!(e["label"].as_str().unwrap().chars().count(), MAX_LABEL);
        assert!(e["label"].as_str().unwrap().starts_with("a b"));
    }
}
