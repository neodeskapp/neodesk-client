//! Allowed programs on Linux: a watcher thread of the root service ends
//! a program the desktop started (the first process of an app unit of a
//! user's systemd) that isn't on the list, first with SIGTERM, then with
//! SIGKILL (see resource_control::programs for what stays).

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use super::sys;
use crate::resource_control::{
    programs::{self, List},
    Outcome, COMPLIANT, PARTIAL,
};

struct Watcher {
    entries: Vec<String>,
    stop: Arc<AtomicBool>,
}

static WATCHER: Mutex<Option<Watcher>> = Mutex::new(None);

pub fn apply(entries: &[String]) -> Outcome {
    let mut watcher = WATCHER.lock().unwrap_or_else(|err| err.into_inner());
    if watcher.as_ref().map(|w| w.entries.as_slice()) == Some(entries) {
        return Outcome::new(PARTIAL, programs::LINUX_DETAIL);
    }
    if let Some(old) = watcher.take() {
        old.stop.store(true, Ordering::Relaxed);
    }
    if entries.is_empty() {
        return Outcome::new(COMPLIANT, "");
    }
    let stop = Arc::new(AtomicBool::new(false));
    let list = List::new(entries, false);
    // Programs running now stay: only those started from here on count
    let since = uptime_ticks();
    let flag = stop.clone();
    std::thread::spawn(move || watch(list, since, flag));
    *watcher = Some(Watcher {
        entries: entries.to_vec(),
        stop,
    });
    Outcome::new(PARTIAL, programs::LINUX_DETAIL)
}

fn ticks_per_second() -> u64 {
    let ticks = unsafe { hbb_common::libc::sysconf(hbb_common::libc::_SC_CLK_TCK) };
    if ticks > 0 {
        ticks as u64
    } else {
        100
    }
}

/// The time since boot in clock ticks, as /proc/<pid>/stat counts a
/// process's start.
fn uptime_ticks() -> u64 {
    let secs: f64 = fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|text| text.split_whitespace().next()?.parse().ok())
        .unwrap_or(0.0);
    (secs * ticks_per_second() as f64) as u64
}

/// A process's parent and start (ticks since boot), from its stat line.
fn stat(pid: u32) -> Option<(u32, u64)> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name in brackets may hold spaces: the fields follow its end
    let rest = &text[text.rfind(')')? + 2..];
    let fields: Vec<_> = rest.split(' ').collect();
    Some((fields.get(1)?.parse().ok()?, fields.get(19)?.parse().ok()?))
}

fn uid(pid: u32) -> Option<u32> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

fn cgroup(pid: u32) -> String {
    fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default()
}

/// The shells of /etc/shells, and the desktop file IDs of the autostart
/// entries of the system and of each person.
fn exempt() -> (Vec<String>, Vec<String>) {
    let shells = fs::read_to_string("/etc/shells")
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('/'))
        .map(str::to_owned)
        .collect();
    let mut dirs = vec!["/etc/xdg/autostart".to_owned()];
    for account in sys::local_accounts() {
        dirs.push(format!("{}/.config/autostart", account.home));
    }
    let mut autostart = Vec::new();
    for dir in dirs {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if let Some(id) = name.strip_suffix(".desktop") {
                    autostart.push(id.to_owned());
                }
            }
        }
    }
    (shells, autostart)
}

fn own_dirs() -> Vec<String> {
    let mut dirs = vec![
        "/usr/share/neodesk/".to_owned(),
        "/usr/lib/neodesk/".to_owned(),
    ];
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        dirs.push(format!("{}/", dir.display()));
    }
    dirs
}

fn watch(list: List, since: u64, stop: Arc<AtomicBool>) {
    let uid_min = sys::uid_min();
    let own = own_dirs();
    let mut exemptions = exempt();
    let mut refreshed = Instant::now();
    // Processes sent SIGTERM, by pid and start, and when
    let mut ended: BTreeMap<(u32, u64), Instant> = BTreeMap::new();
    while !stop.load(Ordering::Relaxed) {
        if refreshed.elapsed() > Duration::from_secs(60) {
            exemptions = exempt();
            refreshed = Instant::now();
        }
        let Ok(entries) = fs::read_dir("/proc") else {
            break;
        };
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            let Some((ppid, start)) = stat(pid) else {
                continue;
            };
            if start < since || uid(pid).map_or(true, |uid| uid < uid_min || uid == 65534) {
                continue;
            }
            let cg = cgroup(pid);
            let Some(unit) = programs::linux_app_unit(&cg) else {
                continue;
            };
            let exe = fs::read_link(format!("/proc/{pid}/exe"))
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default();
            if own.iter().any(|dir| exe.starts_with(dir.as_str())) {
                continue;
            }
            let parent_cg = cgroup(ppid);
            let parent_unit = programs::linux_app_unit(&parent_cg);
            if !programs::linux_ends(
                &list,
                &exe,
                Some(unit),
                parent_unit,
                &exemptions.0,
                &exemptions.1,
            ) {
                continue;
            }
            let signal = match ended.get(&(pid, start)) {
                None => hbb_common::libc::SIGTERM,
                Some(at) if at.elapsed() > Duration::from_secs(3) => hbb_common::libc::SIGKILL,
                Some(_) => continue,
            };
            hbb_common::log::info!(
                "resource control: {exe} ({pid}) is not an allowed program, ending it"
            );
            unsafe { hbb_common::libc::kill(pid as i32, signal) };
            ended.entry((pid, start)).or_insert_with(Instant::now);
        }
        ended.retain(|(pid, start), _| stat(*pid).map_or(false, |(_, s)| s == *start));
        std::thread::sleep(Duration::from_millis(programs::INTERVAL_MS));
    }
}
