//! NeoDesk Headless: file sessions in a helper process that runs as the
//! device's shell account (A283).
//!
//! The service runs as root, so a file session handled in it would read
//! and write as root whatever account the shell runs as. Instead the
//! connection starts `neodesk --file-helper <conn id>` already dropped to
//! the shell account: its supplementary groups, gid and uid are set in the
//! child before it runs, so no path is ever opened, checked or followed as
//! root. The helper does what the connection manager does for a desktop
//! session's files ([`crate::ui_cm_interface`]'s file handler: listings,
//! reads, writes, removes, renames), and talks to the connection over a
//! Unix socket pair in the manager's own IPC framing. A helper that can't
//! start as the account refuses the session; nothing falls back to root.

use std::{
    ffi::CString,
    os::{
        fd::{FromRawFd, OwnedFd},
        unix::{net::UnixStream as StdUnixStream, process::CommandExt},
    },
    process::{Child, Command, Stdio},
    time::Duration,
};

use hbb_common::{
    anyhow::anyhow,
    bail, fs, log,
    tokio::{self, net::UnixStream, sync::mpsc},
    ResultType,
};
use nix::unistd::{Gid, Uid, User};

use crate::ipc::{self, ConnectionTmpl, Data};

/// The argument that runs the helper.
pub const ARG: &str = "--file-helper";

/// The account the helper starts as, read before the fork.
struct Account {
    #[allow(dead_code)]
    name: CString,
    uid: Uid,
    gid: Gid,
    groups: Vec<Gid>,
    home: std::path::PathBuf,
}

fn account(user: &str) -> ResultType<Account> {
    let found = User::from_name(user)
        .map_err(|e| anyhow!("can't look up the account {user}: {e}"))?
        .ok_or_else(|| anyhow!("the account {user} doesn't exist on this computer"))?;
    let name = CString::new(found.name.clone())?;
    let groups = nix::unistd::getgrouplist(&name, found.gid)
        .map_err(|e| anyhow!("can't read the groups of {user}: {e}"))?;
    Ok(Account { name, uid: found.uid, gid: found.gid, groups, home: found.dir })
}

/// Makes `cmd` start as the account: in the child, between fork and exec,
/// its supplementary groups, then gid, then uid, with only system calls on
/// values read before the fork. The child refuses to run when the drop did
/// not hold or root could be taken back.
fn drop_to(cmd: &mut Command, acct: &Account) {
    let (uid, gid, groups) = (acct.uid, acct.gid, acct.groups.clone());
    unsafe {
        cmd.pre_exec(move || {
            nix::unistd::setgroups(&groups).map_err(std::io::Error::from)?;
            nix::unistd::setgid(gid).map_err(std::io::Error::from)?;
            nix::unistd::setuid(uid).map_err(std::io::Error::from)?;
            if Uid::current() != uid || Uid::effective() != uid || Gid::effective() != gid {
                return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "did not drop"));
            }
            if !uid.is_root() && nix::unistd::setuid(Uid::from_raw(0)).is_ok() {
                return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "could go back to root"));
            }
            Ok(())
        });
    }
}

/// Starts the helper as `user`, with one end of a socket pair as its
/// standard input; the other end, framed as an IPC connection, comes back.
pub fn spawn(user: &str, conn_id: i32) -> ResultType<(Child, ConnectionTmpl<UnixStream>)> {
    let acct = account(user)?;
    if acct.uid.is_root() && user != "root" {
        bail!("the account {user} has uid 0");
    }
    let current = Uid::current();
    if !current.is_root() && current != acct.uid {
        bail!("this service can't start a helper as {user}");
    }
    let (ours, theirs) = StdUnixStream::pair()?;
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    cmd.arg(ARG)
        .arg(conn_id.to_string())
        .stdin(Stdio::from(OwnedFd::from(theirs)))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env_clear()
        .env("HOME", &acct.home)
        .env("USER", user)
        .env("LOGNAME", user)
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .current_dir(if acct.home.is_dir() { acct.home.as_path() } else { std::path::Path::new("/") });
    if current.is_root() {
        drop_to(&mut cmd, &acct);
    }
    let child = cmd.spawn().map_err(|e| anyhow!("the file helper did not start as {user}: {e}"))?;
    ours.set_nonblocking(true)?;
    let stream = UnixStream::from_std(ours)?;
    log::info!("NeoDesk Headless: file helper {} runs as {user}", child.id());
    Ok((child, ConnectionTmpl::new(stream)))
}

/// Passes the connection's file messages to the helper and the helper's
/// answers back, as `start_ipc` does with the connection manager. Other
/// messages for the manager are dropped: there is none.
pub async fn bridge(
    mut stream: ConnectionTmpl<UnixStream>,
    mut rx_to_cm: mpsc::UnboundedReceiver<Data>,
    tx_from_cm: mpsc::UnboundedSender<Data>,
) -> ResultType<()> {
    loop {
        tokio::select! {
            res = stream.next() => match res? {
                Some(Data::FileBlockFromCM { id, file_num, data: _, compressed, conn_id }) => {
                    let data = stream.next_raw().await?;
                    tx_from_cm.send(Data::FileBlockFromCM { id, file_num, data: data.into(), compressed, conn_id })?;
                }
                Some(data) => tx_from_cm.send(data)?,
                None => bail!("the file helper ended"),
            },
            res = rx_to_cm.recv() => match res {
                Some(Data::FS(ipc::FS::WriteBlock { id, file_num, data, compressed })) => {
                    stream.send(&Data::FS(ipc::FS::WriteBlock { id, file_num, data: bytes::Bytes::new(), compressed })).await?;
                    stream.send_raw(data).await?;
                }
                Some(data @ Data::FS(_)) => stream.send(&data).await?,
                Some(_) => {}
                None => return Ok(()),
            },
        }
    }
}

/// `neodesk --file-helper <conn id>`: the helper itself, on the socket it
/// got as standard input. Ends with the connection.
pub fn run(args: &[String]) {
    let conn_id = args.first().and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            log::error!("file helper: no runtime: {e}");
            return;
        }
    };
    if let Err(e) = rt.block_on(serve(conn_id)) {
        log::info!("file helper ends: {e}");
    }
}

async fn serve(conn_id: i32) -> ResultType<()> {
    // Standard input is our end of the socket pair
    let std_stream = unsafe { StdUnixStream::from_raw_fd(0) };
    std_stream.set_nonblocking(true)?;
    let mut stream = ConnectionTmpl::new(UnixStream::from_std(std_stream)?);
    let (tx, mut rx) = mpsc::unbounded_channel::<Data>();
    let mut write_jobs: Vec<fs::TransferJob> = Vec::new();
    let mut read_jobs: Vec<fs::TransferJob> = Vec::new();
    let mut tick = tokio::time::interval(Duration::from_millis(5));
    loop {
        tokio::select! {
            res = stream.next() => match res? {
                Some(Data::FS(mut fs)) => {
                    if let ipc::FS::WriteBlock { id, file_num, data: _, compressed } = fs {
                        let data = stream.next_raw().await?;
                        fs = ipc::FS::WriteBlock { id, file_num, data: data.into(), compressed };
                    }
                    crate::ui_cm_interface::handle_fs(fs, &mut write_jobs, &mut read_jobs, &tx, None, conn_id).await;
                }
                Some(_) => {}
                None => return Ok(()),
            },
            Some(data) = rx.recv() => {
                if let Data::FileBlockFromCM { id, file_num, data, compressed, conn_id } = data {
                    stream.send(&Data::FileBlockFromCM { id, file_num, data: bytes::Bytes::new(), compressed, conn_id }).await?;
                    stream.send_raw(data).await?;
                } else {
                    stream.send(&data).await?;
                }
            }
            _ = tick.tick(), if !read_jobs.is_empty() => {
                crate::ui_cm_interface::handle_read_jobs_tick(&mut read_jobs, &tx, conn_id).await?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The helper's rights are the account's: as root, start a helper as
    /// `nobody` and check that it can't read a file only root may read and
    /// can't write into a folder only root may write, and that it reads a
    /// file the account may. Runs only as root (the client's CI runs it in
    /// a container as root; elsewhere it says so and passes).
    #[test]
    fn a_helper_has_the_rights_of_its_account_only() {
        if !Uid::current().is_root() {
            eprintln!("skipped: needs root to drop to another account");
            return;
        }
        let dir = std::env::temp_dir().join(format!("nd-file-helper-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let secret = dir.join("root-only.txt");
        std::fs::write(&secret, "secret").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();
        let open = dir.join("everyone.txt");
        std::fs::write(&open, "hello").unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();

        // A child dropped by the code spawn uses checks what it may do
        let acct = account("nobody").unwrap();
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg(format!(
            "cat {s} >/dev/null 2>&1 && echo READ_SECRET; cat {o} >/dev/null 2>&1 && echo READ_OPEN; \
             touch {d}/new.txt 2>/dev/null && echo WROTE; id -u",
            s = secret.display(),
            o = open.display(),
            d = dir.display()
        ));
        drop_to(&mut cmd, &acct);
        let out = String::from_utf8(cmd.output().unwrap().stdout).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!out.contains("READ_SECRET"), "{out}");
        assert!(out.contains("READ_OPEN"), "{out}");
        assert!(!out.contains("WROTE"), "{out}");
        assert_eq!(out.lines().last().unwrap().trim(), acct.uid.to_string());
    }

    #[test]
    fn an_unknown_account_does_not_start_a_helper() {
        let err = spawn("no-such-account-nd", 1).err().expect("refused");
        assert!(err.to_string().contains("doesn't exist") || err.to_string().contains("can't"), "{err}");
    }
}
