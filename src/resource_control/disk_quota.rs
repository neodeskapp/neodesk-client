//! The usage limits' **Disk space per user**, on the file system the
//! users' homes are on: Linux with the file system's own user quotas
//! (which NeoDesk doesn't turn on: that needs a remount), Windows with
//! NTFS quotas. NeoDesk sets a hard limit for each person's account, never
//! for system accounts, and never below what a user has: a user who
//! already uses more than nine tenths of the limit keeps no limit, as a
//! full home locks people out (no sign-in, no saved settings). Each
//! user's previous limits are kept, and come back when the rule goes.
//!
//! Standard library only, so `rustc --test` runs this file on its own.

use std::collections::BTreeMap;

/// A user's quota as the file system has it. `hard` and `soft` are None
/// for no limit (Windows: limit and warning level).
#[derive(Clone, Debug, PartialEq)]
pub struct User {
    /// UID on Linux, SID on Windows
    pub id: String,
    pub used: u64,
    pub hard: Option<u64>,
    pub soft: Option<u64>,
}

/// What NeoDesk changed for one user: the limits before and the hard
/// limit it set, so a limit someone changed since is left alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub hard: Option<u64>,
    pub soft: Option<u64>,
    pub set: u64,
}

pub type Saved = BTreeMap<String, Change>;

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Set the hard limit (and the warning level) of a user
    Limit {
        id: String,
        hard: u64,
        soft: Option<u64>,
    },
    /// Put a user's limits back
    Restore {
        id: String,
        hard: Option<u64>,
        soft: Option<u64>,
    },
}

/// The warning level that goes with a limit: nine tenths of it.
pub fn soft(limit: u64) -> u64 {
    limit / 10 * 9
}

/// Whether a user has too much already for `limit`.
pub fn over(used: u64, limit: u64) -> bool {
    used > soft(limit)
}

/// The steps that take `users` to `limit` (None: no limit), the changes
/// to keep afterwards, and how many users stay without a limit because
/// they have too much. `warning` sets a warning level at nine tenths
/// (Windows); Linux's soft limit would turn into a hard one after its
/// grace period, so it gets none.
pub fn plan(
    users: &[User],
    limit: Option<u64>,
    saved: &Saved,
    warning: bool,
) -> (Vec<Step>, Saved, usize) {
    let mut steps = Vec::new();
    let mut keep = Saved::new();
    let mut too_full = 0;
    for user in users {
        let ours = saved.get(&user.id);
        // Someone changed the limit NeoDesk set: theirs from now on
        let ours = ours.filter(|change| user.hard == Some(change.set));
        match limit {
            Some(limit) if over(user.used, limit) => {
                too_full += 1;
                if let Some(change) = ours {
                    steps.push(Step::Restore {
                        id: user.id.clone(),
                        hard: change.hard,
                        soft: change.soft,
                    });
                }
            }
            Some(limit) => {
                let change = ours.cloned().unwrap_or(Change {
                    hard: user.hard,
                    soft: user.soft,
                    set: limit,
                });
                let want_soft = warning.then(|| soft(limit));
                if user.hard != Some(limit) || user.soft != want_soft {
                    steps.push(Step::Limit {
                        id: user.id.clone(),
                        hard: limit,
                        soft: want_soft,
                    });
                }
                keep.insert(
                    user.id.clone(),
                    Change {
                        set: limit,
                        ..change
                    },
                );
            }
            None => {
                if let Some(change) = ours {
                    steps.push(Step::Restore {
                        id: user.id.clone(),
                        hard: change.hard,
                        soft: change.soft,
                    });
                }
            }
        }
    }
    // Users who are gone (account removed) need nothing back
    (steps, keep, too_full)
}

/// Saved changes as text, one user per line: id, hard, soft, set, with
/// `-` for no limit.
pub fn saved_text(saved: &Saved) -> String {
    let n = |v: Option<u64>| v.map_or("-".to_owned(), |v| v.to_string());
    saved
        .iter()
        .map(|(id, c)| format!("{id}\t{}\t{}\t{}\n", n(c.hard), n(c.soft), c.set))
        .collect()
}

pub fn parse_saved(text: &str) -> Saved {
    let n = |v: &str| v.parse::<u64>().ok();
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let id = parts.next()?.to_owned();
            let hard = parts.next()?;
            let soft = parts.next()?;
            let set = parts.next()?.parse().ok()?;
            (!id.is_empty()).then(|| {
                (
                    id,
                    Change {
                        hard: n(hard),
                        soft: n(soft),
                        set,
                    },
                )
            })
        })
        .collect()
}

/// The report's reason for a limit that is followed.
pub fn detail(limit: u64, users: usize, too_full: usize, how: &str) -> String {
    let mut out = format!(
        "{} for {} ({how})",
        gb(limit),
        if users == 1 {
            "1 user".to_owned()
        } else {
            format!("{users} users")
        }
    );
    if too_full > 0 {
        out.push_str(&format!(
            ". {} already {} more than nine tenths of it and {} no limit, so they can still sign in",
            if too_full == 1 { "1 user".to_owned() } else { format!("{too_full} users") },
            if too_full == 1 { "uses" } else { "use" },
            if too_full == 1 { "keeps" } else { "keep" },
        ));
    }
    out
}

pub fn gb(bytes: u64) -> String {
    if bytes % 1_000_000_000 == 0 {
        format!("{} GB", bytes / 1_000_000_000)
    } else {
        format!("{:.1} GB", bytes as f64 / 1_000_000_000.0)
    }
}

/// A person's account SID (S-1-5-21-…), and nothing else: the profile
/// list also has keys like `S-1-5-21-…-1001.bak`.
pub fn valid_sid(sid: &str) -> bool {
    sid.starts_with("S-1-5-21-") && sid[2..].bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

/// What the Windows backend reads: the volume of the profiles, its quota
/// state (0 off, 1 tracking, 2 enforcing), whether Windows is still
/// counting the users' files, and each person's account.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowsVolume {
    pub volume: String,
    pub state: u32,
    pub counting: bool,
    pub users: Vec<User>,
}

/// Reads the lines of the Windows backend's script: `volume<TAB>C:<TAB>2`,
/// `flags<TAB>00000301` (FileSystemControlFlags; 0x100 incomplete, 0x200
/// rebuilding) and `user<TAB>SID<TAB>used<TAB>limit<TAB>warning`, with
/// 18446744073709551615 or -1 for no limit.
pub fn windows_volume(text: &str) -> Option<WindowsVolume> {
    let mut out = WindowsVolume::default();
    let limit = |value: &str| value.trim().parse::<u64>().ok().filter(|v| *v != u64::MAX);
    for line in text.lines() {
        let fields: Vec<_> = line.trim_end_matches('\r').split('\t').collect();
        match fields.as_slice() {
            ["volume", volume, state] => {
                out.volume = volume.trim().to_owned();
                out.state = state.trim().parse().ok()?;
            }
            ["flags", flags] => {
                let flags = u32::from_str_radix(flags.trim(), 16).unwrap_or(0);
                out.counting = flags & 0x300 != 0;
            }
            ["user", sid, used, hard, soft] if valid_sid(sid) => out.users.push(User {
                id: sid.to_string(),
                used: used.trim().parse().unwrap_or(0),
                hard: limit(hard),
                soft: limit(soft),
            }),
            _ => {}
        }
    }
    (out.volume.len() == 2 && out.volume.ends_with(':')).then_some(out)
}

/// The message of a PowerShell error, also when it comes as CLIXML (the
/// serialized error stream: `#< CLIXML` and `<S S="Error">` lines).
pub fn ps_error(text: &str) -> String {
    if !text.trim_start().starts_with("#< CLIXML") {
        return text.lines().next().unwrap_or_default().trim().to_owned();
    }
    let mut out = String::new();
    for part in text.split("<S S=\"Error\">").skip(1) {
        let Some(line) = part.split("</S>").next() else {
            continue;
        };
        out.push_str(line);
    }
    let out = out
        .replace("_x000D_", "")
        .replace("_x000A_", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    out.split("At line:")
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub const MACOS: &str = "APFS, the file system of macOS, has no limits per user";

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    fn user(id: &str, used: u64, hard: Option<u64>) -> User {
        User {
            id: id.to_owned(),
            used,
            hard,
            soft: hard.map(soft),
        }
    }

    #[test]
    fn each_user_gets_the_limit_and_the_old_one_is_kept() {
        let users = [
            user("1000", 2 * GB, None),
            user("1001", 1 * GB, Some(50 * GB)),
        ];
        let (steps, saved, too_full) = plan(&users, Some(10 * GB), &Saved::new(), true);
        assert_eq!(too_full, 0);
        assert_eq!(
            steps,
            vec![
                Step::Limit {
                    id: "1000".into(),
                    hard: 10 * GB,
                    soft: Some(9 * GB)
                },
                Step::Limit {
                    id: "1001".into(),
                    hard: 10 * GB,
                    soft: Some(9 * GB)
                },
            ]
        );
        assert_eq!(
            saved["1001"],
            Change {
                hard: Some(50 * GB),
                soft: Some(45 * GB),
                set: 10 * GB
            }
        );
        assert_eq!(saved["1000"].hard, None);

        // The same again: nothing to do, the old limits stay remembered
        let now = [
            user("1000", 2 * GB, Some(10 * GB)),
            user("1001", GB, Some(10 * GB)),
        ];
        let (steps, again, _) = plan(&now, Some(10 * GB), &saved, true);
        assert!(steps.is_empty(), "{steps:?}");
        assert_eq!(again, saved);

        // Lifted: everyone gets their old limits back
        let (steps, after, _) = plan(&now, None, &saved, true);
        assert_eq!(
            steps,
            vec![
                Step::Restore {
                    id: "1000".into(),
                    hard: None,
                    soft: None
                },
                Step::Restore {
                    id: "1001".into(),
                    hard: Some(50 * GB),
                    soft: Some(45 * GB)
                },
            ]
        );
        assert!(after.is_empty());
    }

    #[test]
    fn a_user_with_too_much_keeps_no_limit() {
        let users = [user("1000", 9 * GB + 1, None), user("1001", GB, None)];
        let (steps, saved, too_full) = plan(&users, Some(10 * GB), &Saved::new(), true);
        assert_eq!(too_full, 1);
        assert_eq!(steps.len(), 1);
        assert!(!saved.contains_key("1000"));
        // A user who grew past it after NeoDesk set it gets the old limit back
        let grown = [user("1001", 9 * GB + 1, Some(10 * GB))];
        let (steps, saved_after, too_full) = plan(&grown, Some(10 * GB), &saved, true);
        assert_eq!(too_full, 1);
        assert_eq!(
            steps,
            vec![Step::Restore {
                id: "1001".into(),
                hard: None,
                soft: None
            }]
        );
        assert!(saved_after.is_empty());
        assert!(!over(9 * GB, 10 * GB));
        assert!(over(9 * GB + 1, 10 * GB));
    }

    #[test]
    fn a_limit_someone_changed_since_is_theirs() {
        let mut saved = Saved::new();
        saved.insert(
            "1000".into(),
            Change {
                hard: None,
                soft: None,
                set: 10 * GB,
            },
        );
        let users = [user("1000", GB, Some(20 * GB))];
        let (steps, after, _) = plan(&users, None, &saved, true);
        assert!(steps.is_empty(), "{steps:?}");
        assert!(after.is_empty());
        // With the rule still on, NeoDesk sets its limit again and keeps
        // theirs as the one to put back
        let (steps, after, _) = plan(&users, Some(10 * GB), &saved, true);
        assert_eq!(steps.len(), 1);
        assert_eq!(after["1000"].hard, Some(20 * GB));
    }

    #[test]
    fn saved_changes_survive_a_restart() {
        let mut saved = Saved::new();
        saved.insert(
            "S-1-5-21-1-2-3-1001".into(),
            Change {
                hard: None,
                soft: None,
                set: 5 * GB,
            },
        );
        saved.insert(
            "1000".into(),
            Change {
                hard: Some(3),
                soft: Some(2),
                set: 7,
            },
        );
        assert_eq!(parse_saved(&saved_text(&saved)), saved);
        assert!(parse_saved("junk\n\t1\t2\t3\n").is_empty());
    }

    #[test]
    fn the_reason_says_who_has_no_limit() {
        assert_eq!(
            detail(10 * GB, 2, 0, "NTFS quotas"),
            "10 GB for 2 users (NTFS quotas)"
        );
        assert_eq!(
            detail(10 * GB, 1, 1, "x"),
            "10 GB for 1 user (x). 1 user already uses more than nine tenths of it and keeps no limit, so they can still sign in"
        );
    }

    #[test]
    fn the_windows_script_is_read() {
        let text = "volume\tC:\t2\r\nflags\t00000301\nuser\tS-1-5-21-1-2-3-1001\t2000000\t18446744073709551615\t-1\nuser\tS-1-5-21-1-2-3-1002\t5\t10000000000\t9000000000\nuser\tS-1-5-18\t1\t2\t3\njunk\n";
        let volume = windows_volume(text).unwrap();
        assert_eq!(volume.volume, "C:");
        assert_eq!(volume.state, 2);
        assert!(volume.counting, "0x100: incomplete");
        assert_eq!(
            volume.users,
            vec![
                User {
                    id: "S-1-5-21-1-2-3-1001".into(),
                    used: 2_000_000,
                    hard: None,
                    soft: None
                },
                User {
                    id: "S-1-5-21-1-2-3-1002".into(),
                    used: 5,
                    hard: Some(10 * GB),
                    soft: Some(9 * GB)
                },
            ]
        );
        assert!(
            !windows_volume("volume\tC:\t0\nflags\t00000001\n")
                .unwrap()
                .counting
        );
        assert_eq!(windows_volume("user\tS-1-5-21-1\t1\t2\t3\n"), None);
        assert!(!valid_sid("S-1-5-21-1-2-3-1001.bak"));
        assert!(!valid_sid("S-1-5-21-1'; Remove-Item x"));
        assert!(valid_sid("S-1-5-21-1-2-3-1001"));
    }

    #[test]
    fn linux_gets_no_warning_level() {
        let (steps, _, _) = plan(
            &[user("1000", 0, None)],
            Some(10 * GB),
            &Saved::new(),
            false,
        );
        assert_eq!(
            steps,
            vec![Step::Limit {
                id: "1000".into(),
                hard: 10 * GB,
                soft: None
            }]
        );
    }

    #[test]
    fn powershell_errors_are_read_out_of_clixml() {
        let clixml = "#< CLIXML\r\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\"><S S=\"Error\">Exception calling &quot;Initialize&quot; with &quot;2&quot; argument(s): _x000D__x000A_</S><S S=\"Error\">&quot;Access is denied.&quot;_x000D__x000A_</S><S S=\"Error\">At line:4 char:1_x000D__x000A_</S></Objs>";
        assert_eq!(
            ps_error(clixml),
            "Exception calling \"Initialize\" with \"2\" argument(s): \"Access is denied.\""
        );
        assert_eq!(ps_error("plain failure\nmore"), "plain failure");
    }
}
