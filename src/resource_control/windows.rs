//! Windows: USB storage through the start type of the two USB mass storage
//! drivers (USBSTOR, and UASPStor for USB attached SCSI drives), the way
//! Microsoft describes for blocking USB drives; optical drives through the
//! "CD and DVD: Deny read access" and "Deny write access" policies of
//! Removable Storage Access.
//!
//! A start type of 4 keeps Windows from loading the driver for a drive
//! that is plugged in; a drive plugged in already keeps working until it
//! is unplugged. The optical drive policies hold for drives opened after
//! the change.
//!
//! Every value this changes is remembered with the value it had (none for
//! a value that wasn't there), so a rule that goes puts back exactly that;
//! a value somebody else changed meanwhile is left as it is. Only listed
//! USB devices (whitelist) has no Windows backend yet: such a rule leaves
//! USB storage as it is and is reported as unsupported.
//!
//! The logic runs against the Registry trait, so tests run on any system
//! with a registry in memory.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Backend, OpticalRule, Outcome, UsbRule, COMPLIANT, NONCOMPLIANT, UNSUPPORTED};

pub const USB_DRIVERS: [&str; 2] = [
    r"SYSTEM\CurrentControlSet\Services\USBSTOR",
    r"SYSTEM\CurrentControlSet\Services\UASPStor",
];
pub const OPTICAL_POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows\RemovableStorageDevices\{53f56308-b6bf-11d0-94f2-00a0c91efb8b}";
pub const OPTICAL_VALUES: [&str; 2] = ["Deny_Read", "Deny_Write"];
const DISABLED: u32 = 4;

pub const USB_BLOCKED: &str = "USB drives plugged in already keep working until they are unplugged";
pub const WHITELIST_UNSUPPORTED: &str = "Only listed USB devices can't be enforced on Windows yet";

/// DWORD values under HKEY_LOCAL_MACHINE.
pub trait Registry {
    /// The value, None when it or its key isn't there.
    fn get(&self, key: &str, name: &str) -> Result<Option<u32>, String>;
    fn key_exists(&self, key: &str) -> bool;
    /// Sets the value, making the key when `create` and it isn't there.
    fn set(&mut self, key: &str, name: &str, value: u32) -> Result<(), String>;
    fn delete(&mut self, key: &str, name: &str) -> Result<(), String>;
}

/// What this backend changed: per "key\name", the value before (None: it
/// wasn't there) and the value it set.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Changed {
    #[serde(default)]
    pub values: BTreeMap<String, (Option<u32>, u32)>,
}

pub struct RegistryBackend<R: Registry> {
    pub registry: R,
    pub changed: Changed,
}

fn id(key: &str, name: &str) -> String {
    format!("{key}\\{name}")
}

impl<R: Registry> RegistryBackend<R> {
    /// Sets a value and remembers the one it had, unless this backend set
    /// it before.
    fn change(&mut self, key: &str, name: &str, value: u32) -> Result<(), String> {
        let id = id(key, name);
        let before = match self.changed.values.get(&id) {
            Some((before, _)) => *before,
            None => self.registry.get(key, name)?,
        };
        if before == Some(value) && !self.changed.values.contains_key(&id) {
            // Already so, by somebody else: nothing to put back later
            return Ok(());
        }
        self.registry.set(key, name, value)?;
        self.changed.values.insert(id, (before, value));
        Ok(())
    }

    /// Puts back a value this backend changed. One somebody changed
    /// since stays as it is.
    fn restore(&mut self, key: &str, name: &str) -> Result<(), String> {
        let id = id(key, name);
        let Some((before, set)) = self.changed.values.get(&id).cloned() else {
            return Ok(());
        };
        if self.registry.get(key, name)? == Some(set) {
            match before {
                Some(value) => self.registry.set(key, name, value)?,
                None => self.registry.delete(key, name)?,
            }
        }
        self.changed.values.remove(&id);
        Ok(())
    }

    fn restore_all(&mut self, key_names: &[(&str, &str)]) -> Result<(), String> {
        let mut first = Ok(());
        for (key, name) in key_names {
            if let Err(err) = self.restore(key, name) {
                if first.is_ok() {
                    first = Err(err);
                }
            }
        }
        first
    }
}

fn usb_values() -> Vec<(&'static str, &'static str)> {
    USB_DRIVERS.iter().map(|key| (*key, "Start")).collect()
}

fn optical_values() -> Vec<(&'static str, &'static str)> {
    OPTICAL_VALUES.iter().map(|name| (OPTICAL_POLICY, *name)).collect()
}

impl<R: Registry> Backend for RegistryBackend<R> {
    fn usb(&mut self, rule: &UsbRule) -> Outcome {
        if rule.storage_policy == "blocked" {
            let mut found = false;
            for key in USB_DRIVERS {
                // A driver Windows doesn't have needs nothing
                if !self.registry.key_exists(key) {
                    continue;
                }
                found = true;
                if let Err(err) = self.change(key, "Start", DISABLED) {
                    return Outcome::new(NONCOMPLIANT, format!("USB storage not blocked: {err}"));
                }
            }
            if !found {
                return Outcome::new(NONCOMPLIANT, "Windows has no USB storage driver to block");
            }
            return Outcome::new(COMPLIANT, USB_BLOCKED);
        }
        if let Err(err) = self.restore_all(&usb_values()) {
            return Outcome::new(NONCOMPLIANT, format!("USB storage still blocked: {err}"));
        }
        if rule.limits() {
            Outcome::new(UNSUPPORTED, WHITELIST_UNSUPPORTED)
        } else {
            Outcome::new(COMPLIANT, "")
        }
    }

    fn optical(&mut self, rule: &OpticalRule) -> Outcome {
        if rule.limits() {
            for (key, name) in optical_values() {
                if let Err(err) = self.change(key, name, 1) {
                    return Outcome::new(NONCOMPLIANT, format!("Optical drives not blocked: {err}"));
                }
            }
            return Outcome::new(COMPLIANT, "");
        }
        match self.restore_all(&optical_values()) {
            Ok(()) => Outcome::new(COMPLIANT, ""),
            Err(err) => Outcome::new(NONCOMPLIANT, format!("Optical drives still blocked: {err}")),
        }
    }
}

/// Where the record of what this backend changed is kept: in the
/// registry, so the uninstaller (an administrator, not the service's
/// SYSTEM account) finds it too.
#[cfg(windows)]
fn state_key() -> String {
    format!(r"SOFTWARE\{}\ResourceControl", crate::get_app_name())
}

#[cfg(windows)]
pub fn load_changed() -> Changed {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(state_key())
        .and_then(|key| key.get_value::<String, _>("Changed"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

#[cfg(windows)]
pub fn store_changed(changed: &Changed) {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    let stored = RegKey::predef(HKEY_LOCAL_MACHINE)
        .create_subkey(state_key())
        .and_then(|(key, _)| key.set_value("Changed", &serde_json::to_string(changed).unwrap_or_default()));
    if let Err(err) = stored {
        hbb_common::log::warn!("resource control: what was changed is not on record: {err}");
    }
}

/// The registry of this computer.
#[cfg(windows)]
pub struct LocalMachine;

#[cfg(windows)]
impl Registry for LocalMachine {
    fn get(&self, key: &str, name: &str) -> Result<Option<u32>, String> {
        use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
        let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(key) else {
            return Ok(None);
        };
        match key.get_value::<u32, _>(name) {
            Ok(value) => Ok(Some(value)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    fn key_exists(&self, key: &str) -> bool {
        use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
        RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(key).is_ok()
    }

    fn set(&mut self, key: &str, name: &str, value: u32) -> Result<(), String> {
        use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
        let (key, _) = RegKey::predef(HKEY_LOCAL_MACHINE)
            .create_subkey(key)
            .map_err(|err| err.to_string())?;
        key.set_value(name, &value).map_err(|err| err.to_string())
    }

    fn delete(&mut self, key: &str, name: &str) -> Result<(), String> {
        use winreg::{
            enums::{HKEY_LOCAL_MACHINE, KEY_SET_VALUE},
            RegKey,
        };
        let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(key, KEY_SET_VALUE) else {
            return Ok(());
        };
        match key.delete_value(name) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Memory {
        values: BTreeMap<String, u32>,
        keys: Vec<String>,
        fail_set: bool,
    }

    impl Registry for Memory {
        fn get(&self, key: &str, name: &str) -> Result<Option<u32>, String> {
            Ok(self.values.get(&id(key, name)).copied())
        }
        fn key_exists(&self, key: &str) -> bool {
            self.keys.iter().any(|k| k == key)
        }
        fn set(&mut self, key: &str, name: &str, value: u32) -> Result<(), String> {
            if self.fail_set {
                return Err("Access is denied. (os error 5)".to_owned());
            }
            if !self.key_exists(key) {
                self.keys.push(key.to_owned());
            }
            self.values.insert(id(key, name), value);
            Ok(())
        }
        fn delete(&mut self, key: &str, name: &str) -> Result<(), String> {
            self.values.remove(&id(key, name));
            Ok(())
        }
    }

    fn windows() -> RegistryBackend<Memory> {
        let mut registry = Memory::default();
        for key in USB_DRIVERS {
            registry.keys.push(key.to_owned());
            registry.values.insert(id(key, "Start"), 3);
        }
        RegistryBackend { registry, changed: Changed::default() }
    }

    fn usb(policy: &str) -> UsbRule {
        UsbRule { storage_policy: policy.to_owned(), whitelist: vec!["0781:5583".to_owned()] }
    }

    fn optical(policy: &str) -> OpticalRule {
        OpticalRule { policy: policy.to_owned() }
    }

    fn start(b: &RegistryBackend<Memory>, i: usize) -> Option<u32> {
        b.registry.get(USB_DRIVERS[i], "Start").unwrap()
    }

    #[test]
    fn blocked_usb_storage_disables_both_drivers_and_allowed_puts_them_back() {
        let mut b = windows();
        assert_eq!(b.usb(&usb("blocked")), Outcome::new(COMPLIANT, USB_BLOCKED));
        assert_eq!((start(&b, 0), start(&b, 1)), (Some(4), Some(4)));
        // Again: still remembers the 3 from before
        b.usb(&usb("blocked"));
        assert_eq!(b.changed.values[&id(USB_DRIVERS[0], "Start")], (Some(3), 4));
        assert_eq!(b.usb(&UsbRule::default()), Outcome::new(COMPLIANT, ""));
        assert_eq!((start(&b, 0), start(&b, 1)), (Some(3), Some(3)));
        assert!(b.changed.values.is_empty());
    }

    #[test]
    fn a_driver_windows_lacks_is_left_out() {
        let mut b = windows();
        b.registry.keys.retain(|k| k != USB_DRIVERS[1]);
        b.registry.values.remove(&id(USB_DRIVERS[1], "Start"));
        assert_eq!(b.usb(&usb("blocked")).state, COMPLIANT);
        assert_eq!(start(&b, 1), None);
        let mut b2 = RegistryBackend { registry: Memory::default(), changed: Changed::default() };
        assert_eq!(b2.usb(&usb("blocked")).state, NONCOMPLIANT);
    }

    #[test]
    fn only_listed_devices_is_unsupported_and_lifts_a_block() {
        let mut b = windows();
        b.usb(&usb("blocked"));
        assert_eq!(b.usb(&usb("whitelist")), Outcome::new(UNSUPPORTED, WHITELIST_UNSUPPORTED));
        assert_eq!((start(&b, 0), start(&b, 1)), (Some(3), Some(3)));
    }

    #[test]
    fn what_somebody_else_set_stays() {
        let mut b = windows();
        // An admin disabled USBSTOR before: the block leaves it, and lifting
        // the block doesn't turn it on
        b.registry.values.insert(id(USB_DRIVERS[0], "Start"), 4);
        b.usb(&usb("blocked"));
        b.usb(&UsbRule::default());
        assert_eq!((start(&b, 0), start(&b, 1)), (Some(4), Some(3)));
        // Somebody changed a value this backend set: it stays
        b.usb(&usb("blocked"));
        b.registry.values.insert(id(USB_DRIVERS[1], "Start"), 2);
        b.usb(&UsbRule::default());
        assert_eq!(start(&b, 1), Some(2));
        assert!(b.changed.values.is_empty());
    }

    #[test]
    fn blocked_optical_drives_set_the_deny_policies_and_allowed_removes_them() {
        let mut b = windows();
        assert_eq!(b.optical(&optical("blocked")), Outcome::new(COMPLIANT, ""));
        for name in OPTICAL_VALUES {
            assert_eq!(b.registry.get(OPTICAL_POLICY, name).unwrap(), Some(1));
        }
        assert_eq!(b.optical(&OpticalRule::default()).state, COMPLIANT);
        for name in OPTICAL_VALUES {
            assert_eq!(b.registry.get(OPTICAL_POLICY, name).unwrap(), None, "{name}");
        }
        // A deny policy that was there before stays after the rule goes
        b.registry.set(OPTICAL_POLICY, "Deny_Write", 1).unwrap();
        b.optical(&optical("blocked"));
        b.optical(&OpticalRule::default());
        assert_eq!(b.registry.get(OPTICAL_POLICY, "Deny_Write").unwrap(), Some(1));
        assert_eq!(b.registry.get(OPTICAL_POLICY, "Deny_Read").unwrap(), None);
    }

    #[test]
    fn a_value_that_cannot_be_set_breaks_the_rule() {
        let mut b = windows();
        b.registry.fail_set = true;
        let out = b.usb(&usb("blocked"));
        assert_eq!(out.state, NONCOMPLIANT);
        assert!(out.detail.contains("Access is denied"), "{}", out.detail);
        assert!(b.changed.values.is_empty());
        assert_eq!(b.optical(&optical("blocked")).state, NONCOMPLIANT);
    }

    #[test]
    fn what_was_changed_survives_a_restart() {
        let mut b = windows();
        b.usb(&usb("blocked"));
        let saved = serde_json::to_string(&b.changed).unwrap();
        let mut again = RegistryBackend {
            registry: b.registry,
            changed: serde_json::from_str(&saved).unwrap(),
        };
        again.usb(&UsbRule::default());
        assert_eq!(start(&again, 0), Some(3));
    }
}
