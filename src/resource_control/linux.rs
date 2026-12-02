//! Linux: one udev rules file of NeoDesk's own. USB storage is blocked by
//! taking the authorization of every USB mass storage interface (class
//! 08), so the kernel unbinds its driver; listed vendor:product IDs keep
//! theirs. Optical drives (sr*) get mode 0000, so only root opens them,
//! and udisks leaves them alone. The file holds what the rules ask; it
//! goes when no rule limits anything. After each change the rules are
//! reloaded and run again for the devices that are plugged in, and when a
//! USB block goes, the interfaces it took are authorized again.
//!
//! The logic runs against the System trait, so tests run without udev.

use super::{Backend, OpticalRule, Outcome, UsbRule, COMPLIANT, NONCOMPLIANT};

pub const RULES_FILE: &str = "/etc/udev/rules.d/80-neodesk-resource-control.rules";

/// What the backend needs from the computer.
pub trait System {
    fn read(&self, path: &str) -> Option<String>;
    fn write(&mut self, path: &str, text: &str) -> Result<(), String>;
    fn remove(&mut self, path: &str) -> Result<(), String>;
    /// udevadm control --reload, then udevadm trigger --action=change for
    /// the USB interfaces and block devices
    fn reload(&mut self) -> Result<(), String>;
    /// Authorizes again the USB storage interfaces a block took
    fn authorize_usb_storage(&mut self) -> Result<(), String>;
}

/// The two rules the file holds. The backend gets them one at a time.
pub struct UdevBackend<S: System> {
    pub system: S,
    pub usb: Option<UsbRule>,
    pub optical: Option<OpticalRule>,
}

impl<S: System> UdevBackend<S> {
    pub fn new(system: S) -> Self {
        Self { system, usb: None, optical: None }
    }

    /// The rules file for the rules this backend was given.
    pub fn rules_text(&self) -> Option<String> {
        let usb = self.usb.as_ref().filter(|r| r.limits());
        let optical = self.optical.as_ref().filter(|r| r.limits());
        if usb.is_none() && optical.is_none() {
            return None;
        }
        let mut out = String::from(
            "# NeoDesk resource control: written by NeoDesk from the server's rules,\n# removed when they go. Changes here are overwritten.\nACTION!=\"add|change\", GOTO=\"neodesk_end\"\n",
        );
        if let Some(rule) = usb {
            out.push_str("SUBSYSTEM!=\"usb\", GOTO=\"neodesk_usb_end\"\nENV{DEVTYPE}!=\"usb_interface\", GOTO=\"neodesk_usb_end\"\nATTR{bInterfaceClass}!=\"08\", GOTO=\"neodesk_usb_end\"\n");
            if rule.storage_policy == "whitelist" {
                for entry in &rule.whitelist {
                    if let Some((vendor, product)) = usb_id(entry) {
                        out.push_str(&format!(
                            "ATTRS{{idVendor}}==\"{vendor}\", ATTRS{{idProduct}}==\"{product}\", GOTO=\"neodesk_usb_end\"\n"
                        ));
                    }
                }
            }
            out.push_str("ATTR{authorized}=\"0\"\nLABEL=\"neodesk_usb_end\"\n");
        }
        if optical.is_some() {
            out.push_str("SUBSYSTEM==\"block\", KERNEL==\"sr[0-9]*\", MODE=\"0000\", ENV{UDISKS_IGNORE}=\"1\"\n");
        }
        out.push_str("LABEL=\"neodesk_end\"\n");
        Some(out)
    }

    /// Writes the file for the rules given so far, or removes it.
    fn write_rules(&mut self, usb_went: bool) -> Result<(), String> {
        let want = self.rules_text();
        let have = self.system.read(RULES_FILE);
        if want == have {
            return Ok(());
        }
        match &want {
            Some(text) => self.system.write(RULES_FILE, text)?,
            None => self.system.remove(RULES_FILE)?,
        }
        self.system.reload()?;
        if usb_went {
            self.system.authorize_usb_storage()?;
        }
        Ok(())
    }

    fn usb_blocked_now(&self) -> bool {
        self.system
            .read(RULES_FILE)
            .map_or(false, |text| text.contains("ATTR{authorized}=\"0\""))
    }
}

/// "0781:5583" as udev's lower-case hex vendor and product.
fn usb_id(entry: &str) -> Option<(String, String)> {
    let (vendor, product) = entry.trim().split_once(':')?;
    let hex4 = |s: &str| s.len() == 4 && s.chars().all(|c| c.is_ascii_hexdigit());
    (hex4(vendor) && hex4(product)).then(|| (vendor.to_ascii_lowercase(), product.to_ascii_lowercase()))
}

impl<S: System> Backend for UdevBackend<S> {
    // apply() calls usb before optical: the file is written once both are
    // known, on the optical call
    fn usb(&mut self, rule: &UsbRule) -> Outcome {
        self.usb = Some(rule.clone());
        Outcome::new(COMPLIANT, "")
    }

    fn optical(&mut self, rule: &OpticalRule) -> Outcome {
        self.optical = Some(rule.clone());
        Outcome::new(COMPLIANT, "")
    }
}

impl<S: System> UdevBackend<S> {
    /// Writes the rules file after apply() handed over both rules, and
    /// says what came of it for each.
    pub fn finish(&mut self) -> Result<(), String> {
        let usb_went = self.usb_blocked_now() && !self.usb.as_ref().map_or(false, |r| r.limits());
        self.write_rules(usb_went)
    }
}

/// Outcome of a rule after finish() failed.
pub fn failed(limits: bool, err: &str) -> Outcome {
    Outcome::new(NONCOMPLIANT, if limits { format!("The udev rules could not be written: {err}") } else { format!("The udev rules could not be removed: {err}") })
}

/// This computer.
#[cfg(target_os = "linux")]
pub struct Local;

#[cfg(target_os = "linux")]
impl System for Local {
    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
    fn write(&mut self, path: &str, text: &str) -> Result<(), String> {
        std::fs::write(path, text).map_err(|err| err.to_string())
    }
    fn remove(&mut self, path: &str) -> Result<(), String> {
        match std::fs::remove_file(path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.to_string()),
            _ => Ok(()),
        }
    }
    fn reload(&mut self) -> Result<(), String> {
        for args in [
            &["control", "--reload"][..],
            &["trigger", "--action=change", "--subsystem-match=usb"][..],
            &["trigger", "--action=change", "--subsystem-match=block", "--sysname-match=sr*"][..],
        ] {
            let status = std::process::Command::new("udevadm")
                .args(args)
                .status()
                .map_err(|err| format!("udevadm: {err}"))?;
            if !status.success() {
                return Err(format!("udevadm {} ended with {status}", args.join(" ")));
            }
        }
        Ok(())
    }
    fn authorize_usb_storage(&mut self) -> Result<(), String> {
        let entries = std::fs::read_dir("/sys/bus/usb/devices").map_err(|err| err.to_string())?;
        for entry in entries.flatten() {
            let dir = entry.path();
            let class = std::fs::read_to_string(dir.join("bInterfaceClass")).unwrap_or_default();
            let authorized = std::fs::read_to_string(dir.join("authorized")).unwrap_or_default();
            if class.trim() == "08" && authorized.trim() == "0" {
                std::fs::write(dir.join("authorized"), "1").map_err(|err| format!("{}: {err}", dir.display()))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake {
        files: BTreeMap<String, String>,
        calls: Vec<&'static str>,
    }

    impl System for Fake {
        fn read(&self, path: &str) -> Option<String> {
            self.files.get(path).cloned()
        }
        fn write(&mut self, path: &str, text: &str) -> Result<(), String> {
            self.calls.push("write");
            self.files.insert(path.to_owned(), text.to_owned());
            Ok(())
        }
        fn remove(&mut self, path: &str) -> Result<(), String> {
            self.calls.push("remove");
            self.files.remove(path);
            Ok(())
        }
        fn reload(&mut self) -> Result<(), String> {
            self.calls.push("reload");
            Ok(())
        }
        fn authorize_usb_storage(&mut self) -> Result<(), String> {
            self.calls.push("authorize");
            Ok(())
        }
    }

    fn rules(backend: &mut UdevBackend<Fake>, usb: &str, list: &[&str], optical: &str) {
        backend.usb(&UsbRule { storage_policy: usb.to_owned(), whitelist: list.iter().map(|s| s.to_string()).collect() });
        backend.optical(&OpticalRule { policy: optical.to_owned() });
        backend.finish().unwrap();
    }

    /// The real thing: run as root on a throwaway Linux with udev
    /// (cargo test -- --ignored).
    #[test]
    #[cfg(target_os = "linux")]
    #[ignore = "changes the udev rules of the system it runs on"]
    fn the_rules_file_is_valid_udev_and_goes_again() {
        let mut b = UdevBackend::new(Local);
        b.usb(&UsbRule { storage_policy: "whitelist".to_owned(), whitelist: vec!["0781:5583".to_owned()] });
        b.optical(&OpticalRule { policy: "blocked".to_owned() });
        b.finish().unwrap();
        let verify = std::process::Command::new("udevadm").args(["verify", RULES_FILE]).output().unwrap();
        assert!(verify.status.success(), "{}", String::from_utf8_lossy(&verify.stdout));
        let mut lift = UdevBackend::new(Local);
        lift.usb(&UsbRule::default());
        lift.optical(&OpticalRule::default());
        lift.finish().unwrap();
        assert!(std::fs::metadata(RULES_FILE).is_err(), "the rules file is still there");
    }

    #[test]
    fn a_usb_block_takes_the_storage_interfaces_and_lists_the_allowed_devices() {
        let mut b = UdevBackend::new(Fake::default());
        rules(&mut b, "whitelist", &["0781:5583", "bad", "046D:C52B"], "allowed");
        let text = b.system.files[RULES_FILE].clone();
        assert!(text.contains("ATTR{bInterfaceClass}!=\"08\", GOTO=\"neodesk_usb_end\""), "{text}");
        assert!(text.contains("ATTRS{idVendor}==\"0781\", ATTRS{idProduct}==\"5583\", GOTO=\"neodesk_usb_end\""), "{text}");
        assert!(text.contains("ATTRS{idVendor}==\"046d\", ATTRS{idProduct}==\"c52b\""), "{text}");
        assert!(!text.contains("bad"));
        assert!(text.contains("ATTR{authorized}=\"0\""));
        assert!(!text.contains("sr[0-9]*"));
        assert_eq!(b.system.calls, vec!["write", "reload"]);
    }

    #[test]
    fn the_same_rules_again_change_nothing() {
        let mut b = UdevBackend::new(Fake::default());
        rules(&mut b, "blocked", &[], "blocked");
        let mut again = UdevBackend::new(b.system);
        rules(&mut again, "blocked", &[], "blocked");
        assert_eq!(again.system.calls, vec!["write", "reload"]);
    }

    #[test]
    fn without_a_usb_block_the_interfaces_are_authorized_again_and_the_file_goes() {
        let mut b = UdevBackend::new(Fake::default());
        rules(&mut b, "blocked", &[], "blocked");
        let mut next = UdevBackend::new(b.system);
        rules(&mut next, "allowed", &[], "blocked");
        let text = next.system.files[RULES_FILE].clone();
        assert!(!text.contains("authorized") && text.contains("MODE=\"0000\""), "{text}");
        assert_eq!(next.system.calls, vec!["write", "reload", "write", "reload", "authorize"]);
        let mut last = UdevBackend::new(next.system);
        rules(&mut last, "allowed", &[], "allowed");
        assert!(!last.system.files.contains_key(RULES_FILE));
        assert_eq!(last.system.calls.last(), Some(&"reload"));
        assert!(last.system.calls.ends_with(&["remove", "reload"]));
    }
}
