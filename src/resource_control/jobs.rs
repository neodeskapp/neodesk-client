//! The usage limits' CPU and memory per user on Windows, held with job
//! objects: one named job per signed-in user, with a hard CPU rate cap and
//! a memory limit for all of the job's processes together, as Linux does
//! with each user's slice. A watcher puts every process of a user into the
//! user's job as it starts; what a process in the job starts is in it from
//! the start.
//!
//! Processes of system accounts (services, the desktop window manager,
//! the sign-in screen) and NeoDesk's own are never put in, so the computer
//! and remote help keep working.
//!
//! Standard library only, so `rustc --test` runs this file on its own.

/// How often the watcher looks for new processes.
pub const INTERVAL_MS: u64 = 1000;

/// The job of a user, by their SID. The Global namespace lets the
/// uninstaller, another process, open it and lift the limits.
pub fn job_name(sid: &str) -> String {
    format!("Global\\NeoDeskUsageLimits-{sid}")
}

/// Whether a process goes into its user's job: one of a person's accounts
/// (S-1-5-21-…) in a signed-in session, not NeoDesk.
pub fn limited(sid: &str, session: u32, path: &str, own_dirs: &[&str]) -> bool {
    if !sid.starts_with("S-1-5-21-") || session == 0 {
        return false;
    }
    let lower = path.to_lowercase();
    !own_dirs.iter().any(|dir| {
        let dir = dir.trim_end_matches('\\').to_lowercase();
        !dir.is_empty() && lower.starts_with(&format!("{dir}\\"))
    })
}

/// JOBOBJECT_CPU_RATE_CONTROL_INFORMATION's CpuRate: hundredths of a
/// percent of all processors.
pub fn cpu_rate(percent: u8) -> u32 {
    u32::from(percent.clamp(1, 100)) * 100
}

/// The job's memory limit in bytes for `percent` of `total`.
pub fn memory_limit(total: u64, percent: u8) -> u64 {
    total / 100 * u64::from(percent.clamp(1, 100))
}

pub const DETAIL: &str = "CPU and memory limited for each signed-in user by Windows job objects";
pub const MACOS: &str = "macOS has no way to cap the CPU or memory of a user";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_peoples_processes_in_a_session_are_limited() {
        let own = [r"C:\Program Files\NeoDesk Companion\"];
        let user = "S-1-5-21-1004336348-1177238915-682003330-1001";
        assert!(limited(
            user,
            1,
            r"C:\Program Files\Mozilla Firefox\firefox.exe",
            &own
        ));
        assert!(limited(user, 2, r"C:\Windows\explorer.exe", &own));
        assert!(!limited(user, 0, r"C:\x.exe", &own), "session 0: services");
        assert!(!limited(
            "S-1-5-18",
            1,
            r"C:\Windows\System32\winlogon.exe",
            &own
        ));
        assert!(!limited(
            "S-1-5-90-0-1",
            1,
            r"C:\Windows\System32\dwm.exe",
            &own
        ));
        assert!(!limited(
            user,
            1,
            r"c:\program files\neodesk companion\NeoDesk Companion.exe",
            &own
        ));
    }

    #[test]
    fn limits_are_in_windows_units() {
        assert_eq!(cpu_rate(50), 5000);
        assert_eq!(cpu_rate(100), 10000);
        assert_eq!(cpu_rate(0), 100);
        assert_eq!(memory_limit(16_000_000_000, 25), 4_000_000_000);
        assert!(job_name("S-1-5-21-1-2-3-1001").starts_with("Global\\NeoDeskUsageLimits-S-1-5-21-"));
    }
}
