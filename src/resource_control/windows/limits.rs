//! CPU and memory per user on Windows with a job object per user (see
//! resource_control::jobs). A watcher thread puts each person's process
//! into their job; the limits are on the job, so lifting them takes no
//! process out of it, and the jobs are named so the uninstaller can lift
//! them from another process.

use std::{
    collections::BTreeMap,
    mem::size_of,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use windows::{
    core::{BOOL, HSTRING},
    Win32::System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
            JobObjectCpuRateControlInformation, JobObjectExtendedLimitInformation, OpenJobObjectW,
            SetInformationJobObject, JOBOBJECT_CPU_RATE_CONTROL_INFORMATION,
            JOBOBJECT_CPU_RATE_CONTROL_INFORMATION_0, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_CPU_RATE_CONTROL, JOB_OBJECT_CPU_RATE_CONTROL_ENABLE,
            JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP, JOB_OBJECT_LIMIT_JOB_MEMORY,
        },
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::{PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE},
    },
};

use super::procs::{self, Owned};

/// JOB_OBJECT_SET_ATTRIBUTES (SystemServices, a feature the app doesn't
/// otherwise need)
const JOB_OBJECT_SET_ATTRIBUTES: u32 = 2;

/// The jobs the watcher holds, by SID. HANDLE isn't Send; a job handle
/// may be used from any thread.
struct Jobs(BTreeMap<String, Owned>);
unsafe impl Send for Jobs {}
use crate::resource_control::{jobs, Outcome, UserLimits, COMPLIANT, NONCOMPLIANT};

struct Watcher {
    limits: UserLimits,
    stop: Arc<AtomicBool>,
}

static WATCHER: Mutex<Option<Watcher>> = Mutex::new(None);

fn total_memory() -> u64 {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status) }
        .map(|_| status.ullTotalPhys)
        .unwrap_or(0)
}

/// Sets the job's limits; UserLimits::default() takes them off.
fn set_limits(job: &Owned, limits: &UserLimits, total: u64) -> Result<(), String> {
    let cpu = JOBOBJECT_CPU_RATE_CONTROL_INFORMATION {
        ControlFlags: match limits.cpu_percent {
            Some(_) => JOB_OBJECT_CPU_RATE_CONTROL_ENABLE | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP,
            None => JOB_OBJECT_CPU_RATE_CONTROL(0),
        },
        Anonymous: JOBOBJECT_CPU_RATE_CONTROL_INFORMATION_0 {
            CpuRate: limits.cpu_percent.map_or(0, jobs::cpu_rate),
        },
    };
    let mut memory = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    if let Some(percent) = limits.memory_percent {
        memory.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_JOB_MEMORY;
        memory.JobMemoryLimit = jobs::memory_limit(total, percent) as usize;
    }
    unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectCpuRateControlInformation,
            (&cpu as *const JOBOBJECT_CPU_RATE_CONTROL_INFORMATION).cast(),
            size_of::<JOBOBJECT_CPU_RATE_CONTROL_INFORMATION>() as u32,
        )
        .map_err(|err| format!("CPU limit: {err}"))?;
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&memory as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
        .map_err(|err| format!("memory limit: {err}"))?;
    }
    Ok(())
}

/// Puts every person's process into their job. Errors are the jobs'; a
/// process that can't be put in (one that ended, a protected one) is left.
fn sweep(jobs: &mut Jobs, limits: &UserLimits, total: u64) -> Result<usize, String> {
    let jobs = &mut jobs.0;
    let own = procs::own_dirs();
    let own: Vec<&str> = own.iter().map(String::as_str).collect();
    let mut limited = 0;
    for process in procs::list() {
        if !jobs::limited(&process.sid, process.session, &process.path, &own) {
            continue;
        }
        if !jobs.contains_key(&process.sid) {
            let name = HSTRING::from(jobs::job_name(&process.sid));
            // Opens the job when an earlier NeoDesk process made it
            let job = unsafe { CreateJobObjectW(None, &name) }
                .map(Owned)
                .map_err(|err| format!("job object: {err}"))?;
            set_limits(&job, limits, total)?;
            jobs.insert(process.sid.clone(), job);
        }
        let job = &jobs[&process.sid];
        let Some(handle) = procs::open(
            process.pid,
            PROCESS_SET_QUOTA | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
        ) else {
            continue;
        };
        let mut inside = BOOL(0);
        if unsafe { IsProcessInJob(handle.0, Some(job.0), &mut inside) }.is_ok() && inside.as_bool()
        {
            limited += 1;
            continue;
        }
        if unsafe { AssignProcessToJobObject(job.0, handle.0) }.is_ok() {
            limited += 1;
        }
    }
    Ok(limited)
}

/// Takes the limits off the jobs of everyone signed in, also those an
/// earlier NeoDesk process made.
fn lift_all() -> Result<(), String> {
    let mut sids: Vec<String> = procs::list()
        .into_iter()
        .map(|process| process.sid)
        .filter(|sid| sid.starts_with("S-1-5-21-"))
        .collect();
    sids.sort();
    sids.dedup();
    for sid in sids {
        let name = HSTRING::from(jobs::job_name(&sid));
        if let Ok(job) = unsafe { OpenJobObjectW(JOB_OBJECT_SET_ATTRIBUTES, false, &name) } {
            set_limits(&Owned(job), &UserLimits::default(), 0)?;
        }
    }
    Ok(())
}

pub fn apply(limits: &UserLimits) -> Outcome {
    let mut watcher = WATCHER.lock().unwrap_or_else(|err| err.into_inner());
    if watcher.as_ref().map(|w| w.limits) == Some(*limits) {
        return Outcome::new(COMPLIANT, jobs::DETAIL);
    }
    if let Some(old) = watcher.take() {
        old.stop.store(true, Ordering::Relaxed);
    }
    if !limits.limits() {
        return match lift_all() {
            Ok(()) => Outcome::new(COMPLIANT, ""),
            Err(err) => Outcome::new(
                NONCOMPLIANT,
                format!("Could not lift the usage limits: {err}"),
            ),
        };
    }
    let total = total_memory();
    let mut jobs = Jobs(BTreeMap::new());
    // The first pass here, so the report says whether it worked
    if let Err(err) = sweep(&mut jobs, limits, total) {
        return Outcome::new(
            NONCOMPLIANT,
            format!("Could not limit CPU and memory: {err}"),
        );
    }
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let limits_now = *limits;
    std::thread::spawn(move || {
        while !flag.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(jobs::INTERVAL_MS));
            if flag.load(Ordering::Relaxed) {
                break;
            }
            if let Err(err) = sweep(&mut jobs, &limits_now, total) {
                hbb_common::log::warn!("resource control: usage limits: {err}");
            }
        }
    });
    *watcher = Some(Watcher {
        limits: *limits,
        stop,
    });
    Outcome::new(COMPLIANT, jobs::DETAIL)
}
