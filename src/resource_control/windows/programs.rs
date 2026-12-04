//! Allowed programs on Windows: a watcher thread ends a person's program
//! that isn't on the list right after it starts (see
//! resource_control::programs for what stays).

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use windows::Win32::System::Threading::{TerminateProcess, PROCESS_TERMINATE};

use super::procs;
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
        return Outcome::new(PARTIAL, programs::WINDOWS_DETAIL);
    }
    if let Some(old) = watcher.take() {
        old.stop.store(true, Ordering::Relaxed);
    }
    if entries.is_empty() {
        return Outcome::new(COMPLIANT, "");
    }
    let stop = Arc::new(AtomicBool::new(false));
    let list = List::new(entries, true);
    // Programs running now stay: only those started from here on count
    let since = procs::now();
    let flag = stop.clone();
    std::thread::spawn(move || watch(list, since, flag));
    *watcher = Some(Watcher {
        entries: entries.to_vec(),
        stop,
    });
    Outcome::new(PARTIAL, programs::WINDOWS_DETAIL)
}

fn watch(list: List, since: u64, stop: Arc<AtomicBool>) {
    let windows = procs::windows_dir();
    let own = procs::own_dirs();
    let own: Vec<&str> = own.iter().map(String::as_str).collect();
    while !stop.load(Ordering::Relaxed) {
        for process in procs::list() {
            if process.created < since
                || !process.sid.starts_with("S-1-5-21-")
                || process.session == 0
                || programs::windows_protected(&process.path, &windows, &own)
                || list.allows(&process.path, &[programs::file_name(&process.path)])
            {
                continue;
            }
            if let Some(handle) = procs::open(process.pid, PROCESS_TERMINATE) {
                hbb_common::log::info!(
                    "resource control: {} ({}) is not an allowed program, ending it",
                    process.path,
                    process.pid
                );
                let _ = unsafe { TerminateProcess(handle.0, 1) };
            }
        }
        std::thread::sleep(Duration::from_millis(programs::INTERVAL_MS));
    }
}
