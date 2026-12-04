//! Disk health on Linux through smartctl (smartmontools): the kernel has
//! no S.M.A.R.T. of its own to read. Without smartctl the rule can't be
//! followed and the report says what to install.

use std::{fs, path::Path, time::Duration};

use super::sys;
use crate::resource_control::health::{self, Disk, Health};

pub fn disks() -> Option<Result<Vec<Disk>, String>> {
    let smartctl = sys::find(&["/usr/sbin/smartctl", "/sbin/smartctl", "/usr/bin/smartctl"])?;
    let entries = match fs::read_dir("/sys/block") {
        Ok(entries) => entries,
        Err(err) => return Some(Err(format!("/sys/block: {err}"))),
    };
    let mut names: Vec<_> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            !["loop", "ram", "zram", "dm-", "md", "sr", "nbd", "fd"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
        })
        // Removable media (card readers, sticks) have no S.M.A.R.T.
        .filter(|name| {
            fs::read_to_string(Path::new("/sys/block").join(name).join("removable"))
                .map_or(true, |flag| flag.trim() != "1")
        })
        .collect();
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let device = format!("/dev/{name}");
        // -n standby: a disk that sleeps isn't woken, it counts as unknown
        let answer = sys::run_status(
            smartctl,
            &["--json=c", "-H", "-n", "standby", &device],
            None,
            Duration::from_secs(30),
        );
        let model = fs::read_to_string(Path::new("/sys/block").join(&name).join("device/model"))
            .map(|model| model.trim().to_owned())
            .unwrap_or_default();
        let label = if model.is_empty() {
            name.clone()
        } else {
            format!("{name} ({model})")
        };
        out.push(match answer {
            Ok((_, json, _)) => health::smartctl(&label, &json),
            Err(_) => Disk {
                name: label,
                health: Health::Unknown,
            },
        });
    }
    Some(Ok(out))
}
