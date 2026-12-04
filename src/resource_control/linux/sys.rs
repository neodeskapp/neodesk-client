//! What the Linux backends of the disk and usage rules share: running a
//! tool with a time limit, finding it, and the people's accounts.

use std::{
    io::Read,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// The first of `paths` that exists.
pub fn find(paths: &[&'static str]) -> Option<&'static str> {
    paths
        .iter()
        .copied()
        .find(|path| std::path::Path::new(path).exists())
}

/// Runs `program` with `args` (and `input` on stdin), at most `timeout`
/// long: its output, or why it failed (the first line of its errors).
pub fn run(
    program: &str,
    args: &[&str],
    input: Option<&str>,
    timeout: Duration,
) -> Result<String, String> {
    let (status, out, err) = run_status(program, args, input, timeout)?;
    if status != Some(0) {
        let why = err.lines().next().unwrap_or_default().trim().to_owned();
        return Err(if why.is_empty() {
            format!("{program} ended with {status:?}")
        } else {
            why
        });
    }
    Ok(out)
}

/// As run, but answers the exit code (None: killed) with the output and
/// errors instead of failing on a code other than 0.
pub fn run_status(
    program: &str,
    args: &[&str],
    input: Option<&str>,
    timeout: Duration,
) -> Result<(Option<i32>, String, String), String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("{program}: {err}"))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        use std::io::Write;
        stdin
            .write_all(text.as_bytes())
            .map_err(|err| format!("{program}: {err}"))?;
    }
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    // Read on threads so a full pipe doesn't stall the tool
    let out = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(pipe) = stdout.as_mut() {
            let _ = pipe.read_to_string(&mut text);
        }
        text
    });
    let err = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(pipe) = stderr.as_mut() {
            let _ = pipe.read_to_string(&mut text);
        }
        text
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} did not finish in time"));
            }
            Err(err) => return Err(format!("{program}: {err}")),
        }
    };
    Ok((
        status,
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default(),
    ))
}

pub fn udevadm(args: &[&str]) -> Result<(), String> {
    run("/usr/bin/udevadm", args, None, Duration::from_secs(60)).map(|_| ())
}

/// udevadm's properties of a device (`/sys/...` path).
pub fn udev_properties(sys_path: &str) -> Vec<(String, String)> {
    run(
        "/usr/bin/udevadm",
        &["info", "--query=property", "--path", sys_path],
        None,
        Duration::from_secs(10),
    )
    .unwrap_or_default()
    .lines()
    .filter_map(|line| line.split_once('='))
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect()
}

/// The smallest UID of a person's account, as login.defs has it.
pub fn uid_min() -> u32 {
    std::fs::read_to_string("/etc/login.defs")
        .ok()
        .and_then(|defs| {
            defs.lines().find_map(|line| {
                let mut words = line.split_whitespace();
                (words.next() == Some("UID_MIN"))
                    .then(|| words.next()?.parse().ok())
                    .flatten()
            })
        })
        .unwrap_or(1000)
}

/// A person's account of /etc/passwd.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub name: String,
    pub uid: u32,
    pub home: String,
}

/// The accounts of people: UID_MIN and up, without nobody.
pub fn accounts(passwd: &str, uid_min: u32) -> Vec<Account> {
    passwd
        .lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.split(':').collect();
            let uid: u32 = fields.get(2)?.parse().ok()?;
            let home = fields.get(5)?.to_string();
            (uid >= uid_min && uid != 65534).then(|| Account {
                name: fields[0].to_owned(),
                uid,
                home,
            })
        })
        .collect()
}

pub fn local_accounts() -> Vec<Account> {
    accounts(
        &std::fs::read_to_string("/etc/passwd").unwrap_or_default(),
        uid_min(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peoples_accounts_are_read_from_passwd() {
        let passwd = "root:x:0:0:root:/root:/bin/bash\n\
nobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin\n\
alice:x:1000:1000:Alice:/home/alice:/bin/bash\n\
svc:x:999:999::/var/lib/svc:/usr/sbin/nologin\n\
bad line\n";
        assert_eq!(
            accounts(passwd, 1000),
            vec![Account {
                name: "alice".into(),
                uid: 1000,
                home: "/home/alice".into()
            }]
        );
    }

    #[test]
    fn a_tool_that_hangs_is_stopped() {
        let start = Instant::now();
        let out = run("/bin/sleep", &["10"], None, Duration::from_millis(300));
        assert!(out.unwrap_err().contains("did not finish"));
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(
            run("/bin/cat", &[], Some("hello"), Duration::from_secs(5)).unwrap(),
            "hello"
        );
        assert!(run("/bin/false", &[], None, Duration::from_secs(5)).is_err());
    }
}
