//! Hidden partitions on Linux: a udev rule marks the file system mounted
//! at each listed mount point (by its UUID) with UDISKS_IGNORE, which
//! file managers that use UDisks (GNOME Files, Dolphin) follow. Programs
//! and the terminal can still open the path.

use std::{fs, path::Path};

use super::sys;
use crate::resource_control::{
    hidden, readonly, Outcome, COMPLIANT, NONCOMPLIANT, PARTIAL, UNSUPPORTED,
};

pub const RULES_FILE: &str = "/etc/udev/rules.d/72-neodesk-hidden-partitions.rules";

/// The rules file for these file system UUIDs, None for none.
pub fn rules_text(uuids: &[String]) -> Option<String> {
    if uuids.is_empty() {
        return None;
    }
    let mut out = String::from(
        "# NeoDesk resource control: partitions hidden from file managers, written\n# by NeoDesk from the server's disk rule, removed when it goes.\n",
    );
    for uuid in uuids {
        out.push_str(&format!(
            "SUBSYSTEM==\"block\", ENV{{ID_FS_UUID}}==\"{uuid}\", ENV{{UDISKS_IGNORE}}=\"1\"\n"
        ));
    }
    Some(out)
}

/// The UUIDs a rules file names.
fn uuids_of(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.split("ENV{ID_FS_UUID}==\"").nth(1))
        .filter_map(|rest| rest.split('"').next())
        .map(str::to_owned)
        .collect()
}

fn valid_uuid(uuid: &str) -> bool {
    !uuid.is_empty()
        && uuid
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn trigger(uuid: &str) {
    let _ = sys::udevadm(&[
        "trigger",
        "--settle",
        "--action=change",
        "--subsystem-match=block",
        &format!("--property-match=ID_FS_UUID={uuid}"),
    ]);
}

pub fn apply(entries: &[String]) -> Outcome {
    let mut system: Vec<&str> = super::SYSTEM_MOUNTS.to_vec();
    system.push("/");
    let plan = hidden::linux(entries, &system);
    let before = fs::read_to_string(RULES_FILE).unwrap_or_default();
    let mounts = readonly::mounts(&fs::read_to_string("/proc/self/mountinfo").unwrap_or_default());
    let mut uuids = Vec::new();
    let mut hidden_points = Vec::new();
    let mut not_mounted = Vec::new();
    for point in &plan.hide {
        let Some(mount) = mounts.iter().rev().find(|m| m.point == *point) else {
            not_mounted.push(point.clone());
            continue;
        };
        let uuid = sys::udev_properties(&format!("/sys/dev/block/{}", mount.dev))
            .into_iter()
            .find(|(key, _)| key == "ID_FS_UUID")
            .map(|(_, value)| value)
            .filter(|uuid| valid_uuid(uuid));
        match uuid {
            Some(uuid) => {
                if !uuids.contains(&uuid) {
                    uuids.push(uuid);
                }
                hidden_points.push(point.clone());
            }
            None => not_mounted.push(point.clone()),
        }
    }
    let want = rules_text(&uuids);
    if want.as_deref().unwrap_or_default() != before {
        let result = match &want {
            Some(text) => fs::write(RULES_FILE, text),
            None if Path::new(RULES_FILE).exists() => fs::remove_file(RULES_FILE),
            None => Ok(()),
        }
        .map_err(|err| format!("{RULES_FILE}: {err}"))
        .and_then(|_| sys::udevadm(&["control", "--reload"]));
        if let Err(err) = result {
            return Outcome::new(
                NONCOMPLIANT,
                format!("Could not hide the partitions: {err}"),
            );
        }
        // Old and new devices take the change at once
        let mut changed = uuids_of(&before);
        changed.extend(uuids.iter().cloned());
        changed.sort();
        changed.dedup();
        for uuid in changed {
            trigger(&uuid);
        }
    }
    let mut detail = Vec::new();
    if !hidden_points.is_empty() {
        detail.push(format!(
            "{} hidden from file managers",
            hidden_points.join(", ")
        ));
    }
    if !not_mounted.is_empty() {
        detail.push(format!(
            "{} not mounted now, hidden once mounted",
            not_mounted.join(", ")
        ));
    }
    let left_out = hidden::left_out(&plan, "not a mount point");
    if !left_out.is_empty() {
        detail.push(left_out);
    }
    let state = if plan.hide.is_empty() && plan.refused.is_empty() && plan.ignored.is_empty() {
        COMPLIANT
    } else if hidden_points.is_empty() && not_mounted.is_empty() {
        UNSUPPORTED
    } else if plan.refused.is_empty() && plan.ignored.is_empty() && not_mounted.is_empty() {
        COMPLIANT
    } else {
        PARTIAL
    };
    Outcome::new(state, detail.join(". "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rules_name_each_file_system_and_can_be_read_back() {
        let uuids = vec![
            "0f1e-2d3c".to_owned(),
            "a1b2c3d4-0000-1111-2222-333344445555".to_owned(),
        ];
        let text = rules_text(&uuids).unwrap();
        assert!(text.contains(
            "SUBSYSTEM==\"block\", ENV{ID_FS_UUID}==\"0f1e-2d3c\", ENV{UDISKS_IGNORE}=\"1\"\n"
        ));
        assert_eq!(uuids_of(&text), uuids);
        assert_eq!(rules_text(&[]), None);
        assert!(valid_uuid("0F1E-2D3C"));
        assert!(!valid_uuid("x\", RUN+=\"/bin/sh"));
    }
}
