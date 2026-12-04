//! Read-only removable disks on Windows: the Removable Disks policy "Deny
//! write access", recorded like the other policy values so it goes back as
//! it was. A computer that runs Windows from a USB disk keeps its disks
//! writable.

use super::{RegistryBackend, System, Value};
use crate::resource_control::{readonly, Outcome, COMPLIANT, NONCOMPLIANT, UNSUPPORTED};

pub const REMOVABLE_DISKS: &str = r"SOFTWARE\Policies\Microsoft\Windows\RemovableStorageDevices\{53f5630d-b6bf-11d0-94f2-00a0c91efb8b}";
pub const DENY_WRITE: &str = "Deny_Write";

impl<S: System> RegistryBackend<S> {
    pub(super) fn readonly(&mut self, on: bool) -> Outcome {
        let refused = if on {
            match self.registry.system_disk_on_usb() {
                Ok(false) => None,
                Ok(true) => Some(Outcome::new(UNSUPPORTED, readonly::SYSTEM_DISK_EXTERNAL)),
                Err(err) => Some(Outcome::new(
                    NONCOMPLIANT,
                    format!("Could not tell whether Windows runs from a USB disk: {err}"),
                )),
            }
        } else {
            None
        };
        let result = if on && refused.is_none() {
            self.change(REMOVABLE_DISKS, DENY_WRITE, Value::Dword(1))
        } else {
            self.restore(REMOVABLE_DISKS, DENY_WRITE)
        };
        match (result, refused) {
            (Err(err), _) => Outcome::new(
                NONCOMPLIANT,
                format!(
                    "Could not {} read-only disks: {err}",
                    if on { "enforce" } else { "lift" }
                ),
            ),
            (Ok(()), Some(refused)) => refused,
            (Ok(()), None) if on => Outcome::new(COMPLIANT, readonly::WINDOWS_DETAIL),
            (Ok(()), None) => Outcome::new(COMPLIANT, ""),
        }
    }
}
