//! Disk health on macOS: diskutil's SMARTStatus of each physical disk.

use std::process::Command;

use crate::resource_control::health::{self, Disk};

fn diskutil(args: &[&str]) -> Result<String, String> {
    let out = Command::new("/usr/sbin/diskutil")
        .args(args)
        .output()
        .map_err(|err| format!("diskutil: {err}"))?;
    if !out.status.success() {
        return Err(format!(
            "diskutil {} ended with {}",
            args.join(" "),
            out.status
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn disks() -> Option<Result<Vec<Disk>, String>> {
    Some(diskutil(&["list", "-plist", "physical"]).map(|list| {
        health::diskutil_whole_disks(&list)
            .into_iter()
            .map(|name| match diskutil(&["info", "-plist", &name]) {
                Ok(info) => {
                    let label = health::plist_string(&info, "MediaName")
                        .filter(|media| !media.trim().is_empty())
                        .map_or(name.clone(), |media| format!("{name} ({})", media.trim()));
                    health::diskutil(&label, &info)
                }
                Err(_) => Disk {
                    name,
                    health: health::Health::Unknown,
                },
            })
            .collect()
    }))
}
