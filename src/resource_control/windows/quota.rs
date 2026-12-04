//! Disk space per user on Windows with NTFS quotas on the volume of the
//! user profiles, through the DiskQuota COM object, which answers in
//! numbers whatever Windows' language. NeoDesk
//! turns enforcement on when it was off and puts it back when the rule
//! goes. Only people's accounts (S-1-5-21-…) with a profile get a limit;
//! the volume's default limit stays as it is, so services keep writing.

use std::{
    fs,
    sync::Mutex,
    time::{Duration, Instant},
};

use crate::resource_control::{
    disk_quota::{self, Step},
    Outcome, COMPLIANT, NONCOMPLIANT, PARTIAL, UNSUPPORTED,
};

// The DiskQuota COM object looks up only the accounts asked for; listing
// Win32_DiskQuota resolves every owner of the volume and takes minutes.
const READ: &str = r#"$ErrorActionPreference = 'Stop'
$dir = [Environment]::ExpandEnvironmentVariables((Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList').ProfilesDirectory)
$vol = $dir.Substring(0, 2).ToUpper()
$dq = New-Object -ComObject Microsoft.DiskQuota
$dq.Initialize("$vol\", $false)
$dq.UserNameResolution = 0
"volume`t$vol`t$($dq.QuotaState)"
$flags = 0
if ($dq.QuotaFileIncomplete) { $flags = $flags -bor 0x100 }
if ($dq.QuotaFileRebuilding) { $flags = $flags -bor 0x200 }
"flags`t{0:x8}" -f $flags
function Limit($v) { if ($v -lt 0) { '-1' } else { [uint64]$v } }
Get-ChildItem 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList' | ForEach-Object { $_.PSChildName } | Where-Object { $_ -match '^S-1-5-21-[0-9-]+$' } | ForEach-Object {
  $sid = $_
  $u = $null
  if ($dq.QuotaState -ne 0) {
    try {
      $name = (New-Object System.Security.Principal.SecurityIdentifier($sid)).Translate([System.Security.Principal.NTAccount]).Value
      $u = $dq.FindUser($name)
    } catch {}
  }
  if ($u) { "user`t$sid`t$([uint64]$u.QuotaUsed)`t$(Limit $u.QuotaLimit)`t$(Limit $u.QuotaThreshold)" } else { "user`t$sid`t0`t-1`t-1" }
}
"#;

const SET: &str = r#"$ErrorActionPreference = 'Stop'
function Open-Quota($vol) {
  $dq = New-Object -ComObject Microsoft.DiskQuota
  $dq.Initialize("$vol\", $true)
  $dq.UserNameResolution = 0
  # The object lists its users: unrolled, the caller would get those
  return ,$dq
}
function Set-Quota($vol, $sid, [double]$warn, [double]$limit) {
  $dq = Open-Quota $vol
  $name = (New-Object System.Security.Principal.SecurityIdentifier($sid)).Translate([System.Security.Principal.NTAccount]).Value
  $u = $null
  try { $u = $dq.FindUser($name) } catch {}
  if (-not $u) { $u = $dq.AddUser($name) }
  $u.QuotaThreshold = $warn
  $u.QuotaLimit = $limit
}
function Set-State($vol, [int]$state) {
  $dq = Open-Quota $vol
  $dq.QuotaState = $state
}
"#;

/// The quota state NeoDesk found before it turned enforcement on.
fn state_path() -> std::path::PathBuf {
    hbb_common::config::Config::file().with_file_name("resource-disk-quota-state.txt")
}

fn saved_path() -> std::path::PathBuf {
    hbb_common::config::Config::file().with_file_name("resource-disk-quota.tsv")
}

fn ps(script: &str) -> Result<String, String> {
    crate::fleet::win::ps(script).map_err(|err| crate::resource_control::disk_quota::ps_error(&err))
}

/// A limit for the COM object, which takes -1 for none.
fn number(value: Option<u64>) -> String {
    value.map_or("-1".to_owned(), |v| v.to_string())
}

fn write(path: std::path::PathBuf, text: Option<String>) -> Result<(), String> {
    match text {
        Some(text) => path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|_| fs::write(&path, text)),
        None => match fs::remove_file(&path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        },
    }
    .map_err(|err| format!("{}: {err}", path.display()))
}

static LAST: Mutex<Option<(Instant, Option<u64>, Outcome)>> = Mutex::new(None);

pub fn apply(limit: Option<u64>) -> Outcome {
    let mut last = LAST.lock().unwrap_or_else(|err| err.into_inner());
    if let Some((at, was, outcome)) = last.as_ref() {
        if *was == limit && at.elapsed() < Duration::from_secs(300) {
            return outcome.clone();
        }
    }
    let outcome = run(limit).unwrap_or_else(|err| {
        Outcome::new(
            NONCOMPLIANT,
            format!(
                "Could not {} the disk space limits: {err}",
                if limit.is_some() { "set" } else { "lift" }
            ),
        )
    });
    *last = Some((Instant::now(), limit, outcome.clone()));
    outcome
}

fn run(limit: Option<u64>) -> Result<Outcome, String> {
    let saved = disk_quota::parse_saved(&fs::read_to_string(saved_path()).unwrap_or_default());
    let state_before: Option<u32> = fs::read_to_string(state_path())
        .ok()
        .and_then(|text| text.trim().parse().ok());
    if limit.is_none() && saved.is_empty() && state_before.is_none() {
        return Ok(Outcome::new(COMPLIANT, ""));
    }
    let volume = disk_quota::windows_volume(&ps(READ)?)
        .ok_or_else(|| "Windows did not say where the profiles are".to_owned())?;
    let vol = &volume.volume;
    let Some(limit) = limit else {
        // Lift: the users' limits back, then the volume's state
        let (steps, _, _) = disk_quota::plan(&volume.users, None, &saved, true);
        let mut script = String::from(SET);
        for step in &steps {
            if let Step::Restore { id, hard, soft } = step {
                script.push_str(&format!(
                    "Set-Quota '{vol}' '{id}' {} {}\n",
                    number(*soft),
                    number(*hard)
                ));
            }
        }
        if let Some(state) = state_before {
            script.push_str(&format!("Set-State '{vol}' {state}\n"));
        }
        ps(&script)?;
        write(saved_path(), None)?;
        write(state_path(), None)?;
        return Ok(Outcome::new(COMPLIANT, ""));
    };
    if volume.state != 2 {
        // Enforcement on; Windows counts each user's files first
        if state_before.is_none() {
            write(state_path(), Some(volume.state.to_string()))?;
        }
        ps(&format!("{SET}Set-State '{vol}' 2\n"))?;
        return Ok(Outcome::new(
            PARTIAL,
            "Windows is counting each user's files, the limits follow at the next check",
        ));
    }
    if volume.counting {
        return Ok(Outcome::new(
            PARTIAL,
            "Windows is counting each user's files, the limits follow at the next check",
        ));
    }
    if volume.users.is_empty() {
        return Ok(Outcome::new(
            UNSUPPORTED,
            "No user has a profile on this computer yet",
        ));
    }
    let (steps, keep, too_full) = disk_quota::plan(&volume.users, Some(limit), &saved, true);
    // Saved first: a limit set without its record couldn't be undone
    write(
        saved_path(),
        Some(disk_quota::saved_text(&keep)).filter(|t| !t.is_empty()),
    )?;
    let mut script = String::from(SET);
    for step in &steps {
        let (id, hard, soft) = match step {
            Step::Limit { id, hard, soft } => (id, Some(*hard), *soft),
            Step::Restore { id, hard, soft } => (id, *hard, *soft),
        };
        script.push_str(&format!(
            "Set-Quota '{vol}' '{id}' {} {}\n",
            number(soft),
            number(hard)
        ));
    }
    if !steps.is_empty() {
        ps(&script)?;
    }
    Ok(Outcome::new(
        if too_full > 0 { PARTIAL } else { COMPLIANT },
        disk_quota::detail(limit, keep.len(), too_full, "NTFS quotas"),
    ))
}
