//! The agent's folders, reached and used through folder handles
//! (docs/wazuh-agent-job.md, "Files in the agent's folder").
//!
//! `/var/ossec/etc` belongs to Wazuh's own account, which can put
//! anything at any name in it. So nothing found there is trusted: the
//! client walks to `/var/ossec` through handles without following links,
//! checking that root owns each folder and nobody else can write it, takes
//! the handle of `etc` from there, and opens every file relative to that
//! handle. A read takes only a regular file with one link and a bounded
//! amount of it, and never waits on a pipe. A write makes a new file
//! exclusively under a random name, sets fixed owner and mode on that new
//! file, and renames it through the handle. Nothing is copied from the
//! file it replaces, and nothing is changed by path.

use std::{
    ffi::CString,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::ffi::OsStrExt,
    },
    path::{Component, Path},
    time::SystemTime,
};

use hbb_common::libc;

/// Why something in the agent's folder is not used. It ends `ensure` with
/// `agent_folder_unsafe`.
#[derive(Debug)]
pub struct Unsafe(pub &'static str);

impl std::fmt::Display for Unsafe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Unsafe {}

fn unsafe_err(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::Other, Unsafe(what))
}

/// What made `err` unsafe, if that was it.
pub fn unsafe_reason(err: &io::Error) -> Option<&'static str> {
    err.get_ref()
        .and_then(|inner| inner.downcast_ref::<Unsafe>())
        .map(|u| u.0)
}

/// Who the folders on the way must belong to. In production the walk
/// starts at `/` and every folder belongs to root; tests start below a
/// temporary folder of their own user.
#[derive(Clone, Debug)]
pub struct Trust {
    pub base: std::path::PathBuf,
    pub owner: u32,
}

impl Trust {
    pub fn system() -> Self {
        Trust {
            base: "/".into(),
            owner: 0,
        }
    }
}

/// The owner, group and mode a written file gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    pub uid: u32,
    pub gid: u32,
    pub mode: u32,
}

fn cstr(name: &[u8]) -> io::Result<CString> {
    CString::new(name).map_err(|_| unsafe_err("name"))
}

/// One plain name: no `/`, not `.` or `..`.
fn leaf(name: &str) -> io::Result<CString> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') {
        return Err(unsafe_err("name"));
    }
    cstr(name.as_bytes())
}

fn fstat(fd: RawFd) -> io::Result<libc::stat> {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut st) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(st)
}

fn kind(st: &libc::stat) -> u32 {
    st.st_mode as u32 & libc::S_IFMT as u32
}

fn open_dir_at(dir: RawFd, name: &CString) -> io::Result<OwnedFd> {
    let fd = unsafe {
        libc::openat(
            dir,
            name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        let err = io::Error::last_os_error();
        // ELOOP: a link; ENOTDIR: something else than a folder
        return Err(match err.raw_os_error() {
            Some(libc::ELOOP) | Some(libc::ENOTDIR) => unsafe_err("folder_link"),
            _ => err,
        });
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// A folder on the trusted way: a folder, owned by the trusted owner,
/// writable by nobody else.
fn trusted(st: &libc::stat, owner: u32) -> io::Result<()> {
    if kind(st) != libc::S_IFDIR as u32 {
        return Err(unsafe_err("not_a_folder"));
    }
    if st.st_uid != owner {
        return Err(unsafe_err("folder_owner"));
    }
    if st.st_mode as u32 & 0o022 != 0 {
        return Err(unsafe_err("folder_writable"));
    }
    Ok(())
}

/// A folder held open.
#[derive(Debug)]
pub struct Dir {
    fd: OwnedFd,
}

impl Dir {
    /// Walks from `trust.base` to `path` (which must lie below it) without
    /// following links, each folder on the way and `path` itself owned by
    /// `trust.owner` and writable by nobody else.
    pub fn open_trusted(path: &Path, trust: &Trust) -> io::Result<Dir> {
        let rest = path
            .strip_prefix(&trust.base)
            .map_err(|_| unsafe_err("outside"))?;
        let base = cstr(trust.base.as_os_str().as_bytes())?;
        let fd = unsafe {
            libc::open(
                base.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut dir = unsafe { OwnedFd::from_raw_fd(fd) };
        trusted(&fstat(dir.as_raw_fd())?, trust.owner)?;
        for part in rest.components() {
            let Component::Normal(name) = part else {
                return Err(unsafe_err("name"));
            };
            dir = open_dir_at(dir.as_raw_fd(), &cstr(name.as_bytes())?)?;
            trusted(&fstat(dir.as_raw_fd())?, trust.owner)?;
        }
        Ok(Dir { fd: dir })
    }

    /// A folder inside this one, without following a link. Its owner is
    /// not checked: `etc` belongs to Wazuh's account.
    pub fn open_dir(&self, name: &str) -> io::Result<Dir> {
        let fd = open_dir_at(self.fd.as_raw_fd(), &leaf(name)?)?;
        if fstat(fd.as_raw_fd())?.st_mode as u32 & 0o002 != 0 {
            return Err(unsafe_err("folder_writable"));
        }
        Ok(Dir { fd })
    }

    /// Opens a regular file with one link for reading; None when there is
    /// none. Never follows a link and never waits on a pipe.
    fn open_file(&self, name: &str) -> io::Result<Option<(std::fs::File, libc::stat)>> {
        let fd = unsafe {
            libc::openat(
                self.fd.as_raw_fd(),
                leaf(name)?.as_ptr(),
                libc::O_RDONLY
                    | libc::O_NOFOLLOW
                    | libc::O_NONBLOCK
                    | libc::O_CLOEXEC
                    | libc::O_NOCTTY,
            )
        };
        if fd < 0 {
            let err = io::Error::last_os_error();
            return match err.raw_os_error() {
                Some(libc::ENOENT) => Ok(None),
                Some(libc::ELOOP) => Err(unsafe_err("link")),
                _ => Err(err),
            };
        }
        let file = unsafe { std::fs::File::from_raw_fd(fd) };
        let st = fstat(file.as_raw_fd())?;
        if kind(&st) != libc::S_IFREG as u32 {
            return Err(unsafe_err("not_a_file"));
        }
        if st.st_nlink != 1 {
            return Err(unsafe_err("links"));
        }
        Ok(Some((file, st)))
    }

    /// The whole file, at most `max` bytes; a larger one is unsafe.
    pub fn read(&self, name: &str, max: u64) -> io::Result<Option<Vec<u8>>> {
        let Some((file, st)) = self.open_file(name)? else {
            return Ok(None);
        };
        if st.st_size as u64 > max {
            return Err(unsafe_err("too_large"));
        }
        let mut bytes = Vec::new();
        file.take(max + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max {
            bytes.iter_mut().for_each(|b| *b = 0);
            return Err(unsafe_err("too_large"));
        }
        Ok(Some(bytes))
    }

    /// The first `max` bytes of the file, however large it is.
    pub fn read_prefix(&self, name: &str, max: u64) -> io::Result<Option<Vec<u8>>> {
        let Some((file, _)) = self.open_file(name)? else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        file.take(max).read_to_end(&mut bytes)?;
        Ok(Some(bytes))
    }

    /// When the file was last written; None when there is none.
    pub fn modified(&self, name: &str) -> io::Result<Option<SystemTime>> {
        let Some((file, _)) = self.open_file(name)? else {
            return Ok(None);
        };
        file.metadata()?.modified().map(Some)
    }

    /// Whether the file is there with exactly `bytes`, `owner`'s ids and
    /// mode. Anything unsafe at the name is an error.
    pub fn holds(&self, name: &str, bytes: &[u8], owner: Owner) -> io::Result<bool> {
        let Some((file, st)) = self.open_file(name)? else {
            return Ok(false);
        };
        if st.st_uid != owner.uid
            || st.st_gid != owner.gid
            || st.st_mode as u32 & 0o7777 != owner.mode
            || st.st_size as u64 != bytes.len() as u64
        {
            return Ok(false);
        }
        let mut old = Vec::with_capacity(bytes.len());
        file.take(bytes.len() as u64 + 1).read_to_end(&mut old)?;
        let same = old == bytes;
        old.iter_mut().for_each(|b| *b = 0);
        Ok(same)
    }

    /// Replaces the file `name` with `bytes`: a new file made exclusively
    /// under a random name in this folder, given `owner`'s ids and mode,
    /// synced and renamed over the name. What is at the name must be a
    /// regular file with one link, or nothing; it is never read for its
    /// owner or mode.
    pub fn replace(&self, name: &str, bytes: &[u8], owner: Owner) -> io::Result<()> {
        let target = leaf(name)?;
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let found = unsafe {
            libc::fstatat(
                self.fd.as_raw_fd(),
                target.as_ptr(),
                &mut st,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if found == 0 {
            if kind(&st) != libc::S_IFREG as u32 {
                return Err(unsafe_err("not_a_file"));
            }
            if st.st_nlink != 1 {
                return Err(unsafe_err("links"));
            }
        } else {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::ENOENT) {
                return Err(err);
            }
        }
        let tmp = leaf(&format!(
            ".{name}.neodesk-{}",
            uuid::Uuid::new_v4().simple()
        ))?;
        let fd = unsafe {
            libc::openat(
                self.fd.as_raw_fd(),
                tmp.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o600 as libc::c_uint,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
        let written = (|| -> io::Result<()> {
            file.write_all(bytes)?;
            if unsafe { libc::fchown(file.as_raw_fd(), owner.uid, owner.gid) } != 0 {
                return Err(io::Error::last_os_error());
            }
            if unsafe { libc::fchmod(file.as_raw_fd(), owner.mode as libc::mode_t) } != 0 {
                return Err(io::Error::last_os_error());
            }
            file.sync_all()?;
            if unsafe {
                libc::renameat(
                    self.fd.as_raw_fd(),
                    tmp.as_ptr(),
                    self.fd.as_raw_fd(),
                    target.as_ptr(),
                )
            } != 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        })();
        if written.is_err() {
            unsafe { libc::unlinkat(self.fd.as_raw_fd(), tmp.as_ptr(), 0) };
            return written;
        }
        unsafe { libc::fsync(self.fd.as_raw_fd()) };
        Ok(())
    }

    /// Removes the name from this folder; nothing when it isn't there. A
    /// link is removed, never followed.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        let target = leaf(name)?;
        if unsafe { libc::unlinkat(self.fd.as_raw_fd(), target.as_ptr(), 0) } != 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::ENOENT) {
                return Err(err);
            }
        }
        Ok(())
    }
}

/// The id of the group `wazuh`; None when there is none.
pub fn wazuh_gid() -> Option<u32> {
    let name = CString::new("wazuh").ok()?;
    let group = unsafe { libc::getgrnam(name.as_ptr()) };
    if group.is_null() {
        None
    } else {
        Some(unsafe { (*group).gr_gid })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::PathBuf;

    struct Tree {
        root: PathBuf,
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn me() -> (u32, u32) {
        unsafe { (libc::geteuid(), libc::getegid()) }
    }

    /// root/var/ossec/etc, all ours and 0750 but etc 0770
    fn tree() -> (Tree, Trust) {
        let root = std::env::temp_dir().join(format!(
            "neodesk-wazuh-files-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(root.join("var/ossec/etc")).unwrap();
        for (dir, mode) in [
            ("", 0o755),
            ("var", 0o755),
            ("var/ossec", 0o750),
            ("var/ossec/etc", 0o770),
        ] {
            std::fs::set_permissions(root.join(dir), std::fs::Permissions::from_mode(mode))
                .unwrap();
        }
        let trust = Trust {
            base: root.clone(),
            owner: me().0,
        };
        (Tree { root }, trust)
    }

    fn etc(t: &Tree, trust: &Trust) -> io::Result<Dir> {
        Dir::open_trusted(&t.root.join("var/ossec"), trust)?.open_dir("etc")
    }

    fn owner(mode: u32) -> Owner {
        let (uid, gid) = me();
        Owner { uid, gid, mode }
    }

    fn reason(r: io::Result<impl std::fmt::Debug>) -> &'static str {
        match r {
            Err(err) => unsafe_reason(&err).unwrap_or("not unsafe"),
            Ok(v) => panic!("taken: {v:?}"),
        }
    }

    #[test]
    fn a_plain_file_is_read_and_replaced_with_the_fixed_mode() {
        let (t, trust) = tree();
        let etc_path = t.root.join("var/ossec/etc");
        std::fs::write(etc_path.join("ossec.conf"), b"<ossec_config/>\n").unwrap();
        let dir = etc(&t, &trust).unwrap();
        assert_eq!(
            dir.read("ossec.conf", 100).unwrap().as_deref(),
            Some(&b"<ossec_config/>\n"[..])
        );
        assert_eq!(dir.read("missing", 100).unwrap(), None);
        dir.replace("ossec.conf", b"new", owner(0o660)).unwrap();
        let meta = std::fs::metadata(etc_path.join("ossec.conf")).unwrap();
        assert_eq!(meta.mode() & 0o7777, 0o660);
        assert_eq!(std::fs::read(etc_path.join("ossec.conf")).unwrap(), b"new");
        assert!(dir.holds("ossec.conf", b"new", owner(0o660)).unwrap());
        assert!(!dir.holds("ossec.conf", b"new", owner(0o640)).unwrap());
        assert!(!dir.holds("ossec.conf", b"old", owner(0o660)).unwrap());
        let left: Vec<_> = std::fs::read_dir(&etc_path)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains("neodesk-"))
            .collect();
        assert!(left.is_empty(), "temporary files left: {left:?}");
    }

    #[test]
    fn a_link_at_any_name_is_refused() {
        let (t, trust) = tree();
        let etc_path = t.root.join("var/ossec/etc");
        let outside = t.root.join("outside");
        std::fs::write(&outside, b"keep").unwrap();
        std::os::unix::fs::symlink(&outside, etc_path.join("client.keys")).unwrap();
        let dir = etc(&t, &trust).unwrap();
        assert_eq!(reason(dir.read("client.keys", 100)), "link");
        assert_eq!(reason(dir.read_prefix("client.keys", 100)), "link");
        assert_eq!(reason(dir.holds("client.keys", b"x", owner(0o640))), "link");
        assert_eq!(
            reason(dir.replace("client.keys", b"x", owner(0o640))),
            "not_a_file"
        );
        assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
        // A link in place of etc, of ossec and of var
        for (at, name) in [("var/ossec", "etc"), ("var", "ossec"), ("", "var")] {
            let (t, trust) = tree();
            let real = t.root.join(at).join(name);
            let moved = t.root.join(format!("moved-{name}"));
            std::fs::rename(&real, &moved).unwrap();
            std::os::unix::fs::symlink(&moved, &real).unwrap();
            assert_eq!(reason(etc(&t, &trust)), "folder_link", "{at}/{name}");
        }
    }

    #[test]
    fn a_fifo_is_refused_without_waiting() {
        let (t, trust) = tree();
        let fifo = cstr(
            t.root
                .join("var/ossec/etc/client.keys")
                .as_os_str()
                .as_bytes(),
        )
        .unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let dir = etc(&t, &trust).unwrap();
        let started = std::time::Instant::now();
        assert_eq!(reason(dir.read_prefix("client.keys", 100)), "not_a_file");
        assert_eq!(reason(dir.read("client.keys", 100)), "not_a_file");
        assert_eq!(
            reason(dir.replace("client.keys", b"x", owner(0o640))),
            "not_a_file"
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn a_huge_file_is_not_read_whole() {
        let (t, trust) = tree();
        let path = t.root.join("var/ossec/etc/ossec.conf");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(64 * 1024 * 1024).unwrap();
        let dir = etc(&t, &trust).unwrap();
        assert_eq!(reason(dir.read("ossec.conf", 1024 * 1024)), "too_large");
        assert_eq!(
            dir.read_prefix("ossec.conf", 4096).unwrap().unwrap().len(),
            4096
        );
    }

    #[test]
    fn a_file_with_two_links_is_refused() {
        let (t, trust) = tree();
        let etc_path = t.root.join("var/ossec/etc");
        std::fs::write(t.root.join("elsewhere"), b"keep").unwrap();
        std::fs::hard_link(t.root.join("elsewhere"), etc_path.join("client.keys")).unwrap();
        let dir = etc(&t, &trust).unwrap();
        assert_eq!(reason(dir.read_prefix("client.keys", 100)), "links");
        assert_eq!(
            reason(dir.replace("client.keys", b"x", owner(0o640))),
            "links"
        );
        assert_eq!(std::fs::read(t.root.join("elsewhere")).unwrap(), b"keep");
    }

    #[test]
    fn a_planted_file_with_wide_rights_gives_none_of_them() {
        let (t, trust) = tree();
        let keys = t.root.join("var/ossec/etc/client.keys");
        std::fs::write(&keys, b"planted").unwrap();
        std::fs::set_permissions(&keys, std::fs::Permissions::from_mode(0o666)).unwrap();
        let dir = etc(&t, &trust).unwrap();
        // The same bytes with other rights are not "unchanged"
        assert!(!dir.holds("client.keys", b"planted", owner(0o640)).unwrap());
        dir.replace("client.keys", b"planted", owner(0o640))
            .unwrap();
        assert_eq!(std::fs::metadata(&keys).unwrap().mode() & 0o7777, 0o640);
    }

    #[test]
    fn a_folder_swapped_while_held_gets_nothing() {
        let (t, trust) = tree();
        let etc_path = t.root.join("var/ossec/etc");
        let dir = etc(&t, &trust).unwrap();
        std::fs::rename(&etc_path, t.root.join("var/ossec/etc-held")).unwrap();
        std::fs::create_dir(&etc_path).unwrap();
        dir.replace("client.keys", b"line", owner(0o640)).unwrap();
        assert!(
            !etc_path.join("client.keys").exists(),
            "written into the new folder"
        );
        assert_eq!(
            std::fs::read(t.root.join("var/ossec/etc-held/client.keys")).unwrap(),
            b"line"
        );
    }

    #[test]
    fn the_way_down_must_be_the_owners_alone() {
        let (t, trust) = tree();
        std::fs::set_permissions(t.root.join("var"), std::fs::Permissions::from_mode(0o777))
            .unwrap();
        assert_eq!(reason(etc(&t, &trust)), "folder_writable");
        let (t, trust) = tree();
        std::fs::set_permissions(
            t.root.join("var/ossec/etc"),
            std::fs::Permissions::from_mode(0o777),
        )
        .unwrap();
        assert_eq!(reason(etc(&t, &trust)), "folder_writable");
        let (t, mut trust) = tree();
        trust.owner += 1;
        assert_eq!(reason(etc(&t, &trust)), "folder_owner");
        assert_eq!(
            reason(Dir::open_trusted(Path::new("/elsewhere"), &trust)),
            "outside"
        );
    }
}
