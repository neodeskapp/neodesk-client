//! CPU and memory per user on Windows with a job object per user (see
//! resource_control::jobs). A watcher thread puts each person's process
//! into their job; the limits are on the job, so lifting them takes no
//! process out of it, and the jobs are named so the uninstaller can lift
//! them from another process.

use std::{
    collections::BTreeMap,
    mem::size_of,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use windows::{
    core::{BOOL, HSTRING},
    Win32::Foundation::HANDLE,
    Win32::System::{
        JobObjects::{
            AssignProcessToJobObject, IsProcessInJob, JobObjectCpuRateControlInformation,
            JobObjectExtendedLimitInformation, OpenJobObjectW, SetInformationJobObject,
            JOBOBJECT_CPU_RATE_CONTROL_INFORMATION, JOBOBJECT_CPU_RATE_CONTROL_INFORMATION_0,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_CPU_RATE_CONTROL,
            JOB_OBJECT_CPU_RATE_CONTROL_ENABLE, JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP,
            JOB_OBJECT_LIMIT_JOB_MEMORY,
        },
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::{PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE},
    },
};

use super::procs::{self, Owned};

/// JOB_OBJECT_SET_ATTRIBUTES (SystemServices, a feature the app doesn't
/// otherwise need)
const JOB_OBJECT_SET_ATTRIBUTES: u32 = 2;
const JOB_OBJECT_ALL_ACCESS: u32 = 0x1F_003F;
/// OBJECT_ATTRIBUTES flags: the name stays without an open handle, and an
/// existing object is opened
const OBJ_PERMANENT: u32 = 0x10;
const OBJ_OPENIF: u32 = 0x80;

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root_directory: *mut std::ffi::c_void,
    object_name: *const UnicodeString,
    attributes: u32,
    security_descriptor: *const std::ffi::c_void,
    security_quality_of_service: *const std::ffi::c_void,
}

#[link(name = "ntdll")]
extern "system" {
    fn NtCreateJobObject(
        handle: *mut HANDLE,
        access: u32,
        attributes: *const ObjectAttributes,
    ) -> i32;
    fn NtMakeTemporaryObject(handle: HANDLE) -> i32;
}

/// The user's job, opened or made. Its name outlives NeoDesk's handle
/// (a permanent object, which SYSTEM may make): a job whose name went with
/// the NeoDesk process that made it couldn't be found again after a
/// restart, and its limits couldn't be changed or lifted.
fn user_job(sid: &str) -> Result<Owned, String> {
    let name: Vec<u16> = format!("\\BaseNamedObjects\\NeoDeskUsageLimits-{sid}")
        .encode_utf16()
        .collect();
    let unicode = UnicodeString {
        length: (name.len() * 2) as u16,
        maximum_length: (name.len() * 2) as u16,
        buffer: name.as_ptr(),
    };
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: std::ptr::null_mut(),
        object_name: &unicode,
        attributes: OBJ_PERMANENT | OBJ_OPENIF,
        security_descriptor: std::ptr::null(),
        security_quality_of_service: std::ptr::null(),
    };
    let mut handle = HANDLE::default();
    let status = unsafe { NtCreateJobObject(&mut handle, JOB_OBJECT_ALL_ACCESS, &attributes) };
    if status < 0 {
        return Err(format!("job object: NTSTATUS {:#x}", status as u32));
    }
    Ok(Owned(handle))
}

/// The jobs the watcher holds, by SID. HANDLE isn't Send; a job handle
/// may be used from any thread.
struct Jobs(BTreeMap<String, Owned>);
unsafe impl Send for Jobs {}
use crate::resource_control::{jobs, Outcome, UserLimits, COMPLIANT, NONCOMPLIANT, PARTIAL};

struct Watcher {
    limits: UserLimits,
    stop: Arc<AtomicBool>,
    /// Programs of signed-in users the last sweep couldn't put in their
    /// job: they run in a job object of their own (a program started by a
    /// service or the task scheduler, an installer)
    outside: Arc<AtomicUsize>,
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
    let set_cpu = |info: &JOBOBJECT_CPU_RATE_CONTROL_INFORMATION| unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectCpuRateControlInformation,
            (info as *const JOBOBJECT_CPU_RATE_CONTROL_INFORMATION).cast(),
            size_of::<JOBOBJECT_CPU_RATE_CONTROL_INFORMATION>() as u32,
        )
    };
    if let Err(err) = set_cpu(&cpu) {
        if limits.cpu_percent.is_some() {
            return Err(format!("CPU limit: {err}"));
        }
        // Where Windows doesn't take the cap off, a cap of all of the
        // processors is none
        let all = JOBOBJECT_CPU_RATE_CONTROL_INFORMATION {
            ControlFlags: JOB_OBJECT_CPU_RATE_CONTROL_ENABLE | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP,
            Anonymous: JOBOBJECT_CPU_RATE_CONTROL_INFORMATION_0 { CpuRate: 10_000 },
        };
        set_cpu(&all).map_err(|again| format!("CPU limit: {err}, then {again}"))?;
    }
    unsafe {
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
/// Answers how many programs (outside the Windows folder) stay outside.
fn sweep(jobs: &mut Jobs, limits: &UserLimits, total: u64) -> Result<usize, String> {
    let jobs = &mut jobs.0;
    let own = procs::own_dirs();
    let own: Vec<&str> = own.iter().map(String::as_str).collect();
    let windows = format!("{}\\", procs::windows_dir().to_lowercase());
    let mut outside = 0;
    for process in procs::list() {
        if !jobs::limited(&process.sid, process.session, &process.path, &own) {
            continue;
        }
        if !jobs.contains_key(&process.sid) {
            // Opens the job when an earlier NeoDesk process made it
            let job = user_job(&process.sid)?;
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
            continue;
        }
        if unsafe { AssignProcessToJobObject(job.0, handle.0) }.is_err()
            && !process.path.to_lowercase().starts_with(&windows)
        {
            outside += 1;
        }
    }
    Ok(outside)
}

fn outcome(outside: usize) -> Outcome {
    if outside == 0 {
        return Outcome::new(COMPLIANT, jobs::DETAIL);
    }
    Outcome::new(
        PARTIAL,
        format!(
            "{}, but {} in job objects of their own {} not limited",
            jobs::DETAIL,
            if outside == 1 {
                "1 program".to_owned()
            } else {
                format!("{outside} programs")
            },
            if outside == 1 { "is" } else { "are" },
        ),
    )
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
    let mut failed = None;
    for sid in sids {
        let name = HSTRING::from(jobs::job_name(&sid));
        match unsafe { OpenJobObjectW(JOB_OBJECT_SET_ATTRIBUTES | 0x0001_0000, false, &name) } {
            Ok(job) => {
                let job = Owned(job);
                // The name goes once the last process of the job ends
                unsafe { NtMakeTemporaryObject(job.0) };
                if let Err(err) = set_limits(&job, &UserLimits::default(), 0) {
                    hbb_common::log::warn!("resource control: lifting the limits of {sid}: {err}");
                    failed = Some(err);
                } else {
                    hbb_common::log::info!("resource control: usage limits of {sid} lifted");
                }
            }
            Err(err) => {
                hbb_common::log::debug!("resource control: no usage limits job for {sid}: {err}")
            }
        }
    }
    failed.map_or(Ok(()), Err)
}

pub fn apply(limits: &UserLimits) -> Outcome {
    let mut watcher = WATCHER.lock().unwrap_or_else(|err| err.into_inner());
    if let Some(w) = watcher.as_ref().filter(|w| w.limits == *limits) {
        return outcome(w.outside.load(Ordering::Relaxed));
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
    let first = match sweep(&mut jobs, limits, total) {
        Ok(outside) => outside,
        Err(err) => {
            return Outcome::new(
                NONCOMPLIANT,
                format!("Could not limit CPU and memory: {err}"),
            )
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let outside = Arc::new(AtomicUsize::new(first));
    let count = outside.clone();
    let limits_now = *limits;
    std::thread::spawn(move || {
        while !flag.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(jobs::INTERVAL_MS));
            if flag.load(Ordering::Relaxed) {
                break;
            }
            match sweep(&mut jobs, &limits_now, total) {
                Ok(n) => count.store(n, Ordering::Relaxed),
                Err(err) => hbb_common::log::warn!("resource control: usage limits: {err}"),
            }
        }
    });
    *watcher = Some(Watcher {
        limits: *limits,
        stop,
        outside,
    });
    outcome(first)
}
