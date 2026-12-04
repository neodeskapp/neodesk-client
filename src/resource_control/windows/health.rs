//! Disk health on Windows from the storage module (MSFT_PhysicalDisk),
//! which folds a disk's S.M.A.R.T. failure prediction into its health.
//! Read once in five minutes at most: the USB hotplug turns apply the
//! rules more often.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use crate::resource_control::health::{self, Disk};

type Answer = Result<Vec<Disk>, String>;

static LAST: Mutex<Option<(Instant, Answer)>> = Mutex::new(None);

pub fn disks() -> Option<Answer> {
    let mut last = LAST.lock().unwrap_or_else(|err| err.into_inner());
    if let Some((at, answer)) = last.as_ref() {
        if at.elapsed() < Duration::from_secs(300) {
            return Some(answer.clone());
        }
    }
    let answer = crate::fleet::win::ps(
        "Get-CimInstance -Namespace root/Microsoft/Windows/Storage -ClassName MSFT_PhysicalDisk -ErrorAction Stop | \
ForEach-Object { \"{0}`t{1}\" -f [int]$_.HealthStatus, $_.FriendlyName }",
    )
    .map(|text| health::windows_disks(&text))
    .map_err(|err| err.lines().next().unwrap_or_default().to_owned());
    *last = Some((Instant::now(), answer.clone()));
    Some(answer)
}
