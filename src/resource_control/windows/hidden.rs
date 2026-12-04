//! Hidden partitions on Windows: File Explorer's NoDrives policy, a bit
//! per drive letter. Bits another policy set stay, and only NeoDesk's go
//! when the rule does. Programs can still open the drives.

use super::{id, RegistryBackend, System, Value};
use crate::resource_control::{hidden, Outcome, COMPLIANT, NONCOMPLIANT, PARTIAL, UNSUPPORTED};

pub const EXPLORER: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer";
pub const NO_DRIVES: &str = "NoDrives";

fn system_drive() -> char {
    std::env::var("SystemDrive")
        .ok()
        .and_then(|drive| drive.chars().next())
        .filter(char::is_ascii_alphabetic)
        .unwrap_or('C')
}

impl<S: System> RegistryBackend<S> {
    pub(super) fn hide(&mut self, entries: &[String]) -> Outcome {
        self.hide_with(entries, system_drive())
    }

    pub(super) fn hide_with(&mut self, entries: &[String], system: char) -> Outcome {
        let plan = hidden::windows(entries, system);
        let mask = hidden::no_drives_mask(&plan.hide);
        let result = if mask == 0 {
            self.restore(EXPLORER, NO_DRIVES)
        } else {
            // On top of what was there before NeoDesk
            let before = match self.changed.values.get(&id(EXPLORER, NO_DRIVES)) {
                Some((before, _)) => Ok(before.clone()),
                None => self.registry.get(EXPLORER, NO_DRIVES),
            };
            before.and_then(|before| {
                let base = match before {
                    Some(Value::Dword(bits)) => bits,
                    _ => 0,
                };
                self.change(EXPLORER, NO_DRIVES, Value::Dword(base | mask))
            })
        };
        if let Err(err) = result {
            return Outcome::new(NONCOMPLIANT, format!("Could not hide the drives: {err}"));
        }
        let mut detail = Vec::new();
        if !plan.hide.is_empty() {
            let letters: Vec<_> = plan.hide.iter().map(|l| format!("{l}:")).collect();
            detail.push(format!(
                "{} hidden in File Explorer from the next sign-in",
                letters.join(", ")
            ));
        }
        let left_out = hidden::left_out(&plan, "not a drive letter");
        if !left_out.is_empty() {
            detail.push(left_out);
        }
        let state = if plan.refused.is_empty() && plan.ignored.is_empty() {
            COMPLIANT
        } else if plan.hide.is_empty() {
            UNSUPPORTED
        } else {
            PARTIAL
        };
        Outcome::new(state, detail.join(". "))
    }
}
