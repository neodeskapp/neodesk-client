//! Disk space per user on Linux with the file system's own user quotas,
//! set through quotactl(2) (no quota tools needed). NeoDesk doesn't turn
//! quotas on: that needs the usrquota mount option or the ext4 quota
//! feature, and a remount. A home on a file system without them keeps no
//! limit and the report says so.

use std::{collections::BTreeMap, ffi::CString, fs, os::unix::fs::MetadataExt};

use super::sys;
use crate::resource_control::{
    disk_quota::{self, Step, User},
    Outcome, COMPLIANT, NONCOMPLIANT, PARTIAL, UNSUPPORTED,
};

const USRQUOTA: i32 = 0;
const Q_GETINFO: i32 = 0x800005;
const Q_GETQUOTA: i32 = 0x800007;
const Q_SETQUOTA: i32 = 0x800008;
/// if_dqblk's dqb_valid for the block limits
const QIF_BLIMITS: u32 = 1;
/// The limits count in blocks of 1 KiB
const BLOCK: u64 = 1024;

#[repr(C)]
#[derive(Default)]
struct DqBlk {
    bhardlimit: u64,
    bsoftlimit: u64,
    curspace: u64,
    ihardlimit: u64,
    isoftlimit: u64,
    curinodes: u64,
    btime: u64,
    itime: u64,
    valid: u32,
}

#[repr(C)]
#[derive(Default)]
struct DqInfo {
    bgrace: u64,
    igrace: u64,
    flags: u32,
    valid: u32,
}

extern "C" {
    fn quotactl(
        cmd: i32,
        special: *const hbb_common::libc::c_char,
        id: i32,
        addr: *mut hbb_common::libc::c_char,
    ) -> i32;
}

fn qcmd(cmd: i32) -> i32 {
    ((cmd as u32) << 8 | USRQUOTA as u32) as i32
}

fn call(
    cmd: i32,
    special: &CString,
    id: u32,
    addr: *mut hbb_common::libc::c_char,
) -> Result<(), String> {
    if unsafe { quotactl(qcmd(cmd), special.as_ptr(), id as i32, addr) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

fn quotas_on(special: &CString) -> bool {
    let mut info = DqInfo::default();
    call(Q_GETINFO, special, 0, (&mut info as *mut DqInfo).cast()).is_ok()
}

fn get(special: &CString, uid: u32) -> Result<User, String> {
    let mut blk = DqBlk::default();
    call(Q_GETQUOTA, special, uid, (&mut blk as *mut DqBlk).cast())?;
    let limit = |blocks: u64| (blocks > 0).then(|| blocks * BLOCK);
    Ok(User {
        id: uid.to_string(),
        used: blk.curspace,
        hard: limit(blk.bhardlimit),
        soft: limit(blk.bsoftlimit),
    })
}

fn set(special: &CString, uid: u32, hard: Option<u64>, soft: Option<u64>) -> Result<(), String> {
    let blocks = |bytes: Option<u64>| bytes.map_or(0, |bytes| (bytes + BLOCK - 1) / BLOCK);
    let mut blk = DqBlk {
        bhardlimit: blocks(hard),
        bsoftlimit: blocks(soft),
        valid: QIF_BLIMITS,
        ..DqBlk::default()
    };
    call(Q_SETQUOTA, special, uid, (&mut blk as *mut DqBlk).cast())
}

fn saved_path() -> std::path::PathBuf {
    hbb_common::config::Config::file().with_file_name("resource-disk-quota.tsv")
}

pub fn apply(limit: Option<u64>) -> Outcome {
    let saved = disk_quota::parse_saved(&fs::read_to_string(saved_path()).unwrap_or_default());
    if limit.is_none() && saved.is_empty() {
        return Outcome::new(COMPLIANT, "");
    }
    // The people's accounts, by the file system their home is on
    let mut by_fs: BTreeMap<u64, Vec<u32>> = BTreeMap::new();
    for account in sys::local_accounts() {
        if let Ok(meta) = fs::metadata(&account.home) {
            by_fs.entry(meta.dev()).or_default().push(account.uid);
        }
    }
    let mut users = Vec::new();
    let mut device_of = BTreeMap::new();
    let mut without_quotas = 0;
    for (dev, uids) in by_fs {
        let major = ((dev >> 8) & 0xfff) | ((dev >> 32) & !0xfff);
        let minor = (dev & 0xff) | ((dev >> 12) & !0xff);
        let Ok(special) = CString::new(format!("/dev/block/{major}:{minor}")) else {
            continue;
        };
        if !quotas_on(&special) {
            without_quotas += uids.len();
            continue;
        }
        for uid in uids {
            match get(&special, uid) {
                Ok(user) => {
                    device_of.insert(user.id.clone(), (special.clone(), uid));
                    users.push(user);
                }
                Err(_) => without_quotas += 1,
            }
        }
    }
    let (steps, keep, too_full) = disk_quota::plan(&users, limit, &saved, false);
    let mut failed = None;
    for step in &steps {
        let (id, hard, soft) = match step {
            Step::Limit { id, hard, soft } => (id, Some(*hard), *soft),
            Step::Restore { id, hard, soft } => (id, *hard, *soft),
        };
        if let Some((special, uid)) = device_of.get(id) {
            if let Err(err) = set(special, *uid, hard, soft) {
                failed = Some(err);
            }
        }
    }
    let saved_text = disk_quota::saved_text(&keep);
    let written = if keep.is_empty() {
        match fs::remove_file(saved_path()) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        }
    } else {
        saved_path()
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|_| fs::write(saved_path(), saved_text))
    };
    if let Some(err) = failed.or_else(|| written.err().map(|err| err.to_string())) {
        return Outcome::new(
            NONCOMPLIANT,
            format!(
                "Could not {} the disk space limits: {err}",
                if limit.is_some() { "set" } else { "lift" }
            ),
        );
    }
    let Some(limit) = limit else {
        return Outcome::new(COMPLIANT, "");
    };
    if users.is_empty() {
        return Outcome::new(
            UNSUPPORTED,
            "The users' homes are on a file system without user quotas (usrquota), which NeoDesk doesn't turn on",
        );
    }
    let limited = keep.len();
    let mut detail = disk_quota::detail(limit, limited, too_full, "file system quotas");
    if without_quotas > 0 {
        detail.push_str(&format!(
            ". {} on a file system without user quotas",
            if without_quotas == 1 {
                "1 home is".to_owned()
            } else {
                format!("{without_quotas} homes are")
            }
        ));
    }
    Outcome::new(
        if without_quotas > 0 || too_full > 0 {
            PARTIAL
        } else {
            COMPLIANT
        },
        detail,
    )
}
