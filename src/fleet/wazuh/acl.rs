//! What the Windows part decides without calling Windows: whether an
//! access list leaves a folder or file to SYSTEM, Administrators and
//! TrustedInstaller, and what an exit code of msiexec means. win.rs reads
//! the lists and runs msiexec; the decisions are here, standard library
//! only, so their tests run everywhere
//! (`rustc --edition 2021 --test src/fleet/wazuh/acl.rs`).

pub const SYSTEM: &str = "S-1-5-18";
pub const ADMINS: &str = "S-1-5-32-544";
pub const TRUSTED_INSTALLER: &str =
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

// Access rights that let someone change a folder's contents or the
// folder itself (winnt.h)
pub const FILE_ADD_FILE: u32 = 0x0002;
pub const FILE_ADD_SUBDIRECTORY: u32 = 0x0004;
pub const FILE_WRITE_EA: u32 = 0x0010;
pub const FILE_DELETE_CHILD: u32 = 0x0040;
pub const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
pub const DELETE: u32 = 0x0001_0000;
pub const WRITE_DAC: u32 = 0x0004_0000;
pub const WRITE_OWNER: u32 = 0x0008_0000;
pub const GENERIC_ALL: u32 = 0x1000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
/// What renames, replaces or re-permits a folder on the way.
pub const CHANGES_FOLDER: u32 = DELETE | FILE_DELETE_CHILD | WRITE_DAC | WRITE_OWNER | GENERIC_ALL;
/// What also puts something into the folder.
pub const FILLS_FOLDER: u32 = CHANGES_FOLDER
    | FILE_ADD_FILE
    | FILE_ADD_SUBDIRECTORY
    | FILE_WRITE_EA
    | FILE_WRITE_ATTRIBUTES
    | GENERIC_WRITE;
/// Any right at all: who may read a key file.
pub const ANY: u32 = u32::MAX;

/// The kinds of access entries (ACE types) and the flag that matters.
pub const ACCESS_ALLOWED: u8 = 0;
pub const ACCESS_DENIED: u8 = 1;
pub const INHERIT_ONLY: u8 = 0x08;

/// Whom an entry or the owner names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    System,
    Administrators,
    TrustedInstaller,
    /// Anyone else, CREATOR OWNER and SIDs that can't be read included
    Other,
}

impl Who {
    /// From a SID's text form.
    pub fn of(sid: &str) -> Who {
        match sid {
            SYSTEM => Who::System,
            ADMINS => Who::Administrators,
            TRUSTED_INSTALLER => Who::TrustedInstaller,
            _ => Who::Other,
        }
    }

    fn trusted(self) -> bool {
        self != Who::Other
    }
}

/// One entry of an access list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: u8,
    pub flags: u8,
    pub mask: u32,
    pub who: Who,
}

/// Whether nobody but SYSTEM, Administrators and TrustedInstaller has any
/// of `rights` on the object: its owner must be one of them, it must have
/// a list (none lets everyone do anything), entries that apply only to
/// what is made inside (inherit-only) don't count, denied entries only
/// take rights away, and an entry of another kind (object, callback) is
/// not understood and refused. Err gives the reason.
pub fn only_trusted(owner: Who, dacl: Option<&[Entry]>, rights: u32) -> Result<(), &'static str> {
    if !owner.trusted() {
        return Err("owner");
    }
    let Some(entries) = dacl else {
        return Err("no_list");
    };
    for e in entries {
        if e.flags & INHERIT_ONLY != 0 || e.kind == ACCESS_DENIED {
            continue;
        }
        if e.kind != ACCESS_ALLOWED {
            return Err("unknown_entry");
        }
        if e.mask & rights != 0 && !e.who.trusted() {
            return Err("writable");
        }
    }
    Ok(())
}

/// Whether a file of the agent is as NeoDesk writes it: its list
/// protected (nothing inherited from the folder, so an entry added to the
/// folder later never reaches it) and nobody but SYSTEM, Administrators
/// and TrustedInstaller with any right. Err gives the reason.
pub fn private_file(
    owner: Who,
    protected: bool,
    dacl: Option<&[Entry]>,
) -> Result<(), &'static str> {
    if !protected {
        return Err("inherited");
    }
    only_trusted(owner, dacl, ANY)
}

/// What an exit code of msiexec means for the job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Msi {
    /// 0
    Done,
    /// 3010: installed, the new files take effect after a restart
    RestartNeeded,
    /// 1641: installed, and Windows Installer started a restart
    Restarting,
    /// 1605: the product isn't installed (an uninstall is done)
    NotInstalled,
    /// 1618: another installation is running
    Busy,
    /// Anything else, or no code (a timeout, a kill)
    Failed,
}

pub fn msi_exit(code: Option<i32>) -> Msi {
    match code {
        Some(0) => Msi::Done,
        Some(3010) => Msi::RestartNeeded,
        Some(1641) => Msi::Restarting,
        Some(1605) => Msi::NotInstalled,
        Some(1618) => Msi::Busy,
        _ => Msi::Failed,
    }
}

/// A sentence for the console about an exit code that is not plain
/// success; msiexec prints nothing under /qn.
pub fn msi_sentence(code: Option<i32>) -> String {
    match msi_exit(code) {
        Msi::Done => "Windows Installer finished.".to_owned(),
        Msi::RestartNeeded => {
            "Windows Installer finished, but a restart of Windows is needed (3010).".to_owned()
        }
        Msi::Restarting => "Windows Installer finished and restarts Windows (1641).".to_owned(),
        Msi::NotInstalled => "The product is not installed (1605).".to_owned(),
        Msi::Busy => {
            "Another installation is running on this computer (1618); try again when it is done."
                .to_owned()
        }
        Msi::Failed => match code {
            Some(c) => format!("Windows Installer failed ({c})."),
            None => "Windows Installer did not finish.".to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(kind: u8, flags: u8, mask: u32, who: Who) -> Entry {
        Entry {
            kind,
            flags,
            mask,
            who,
        }
    }

    const READ: u32 = 0x0012_00a9;

    #[test]
    fn only_systems_and_administrators_may_change_the_folder() {
        let admins_full = e(ACCESS_ALLOWED, 0, 0x001f_01ff, Who::Administrators);
        let system_full = e(ACCESS_ALLOWED, 0, 0x001f_01ff, Who::System);
        let users_read = e(ACCESS_ALLOWED, 0, READ, Who::Other);
        let stock = [system_full, admins_full, users_read];
        // Wazuh's MSI folder: users may read, nobody else may write
        assert_eq!(
            only_trusted(Who::System, Some(&stock), FILLS_FOLDER),
            Ok(())
        );
        // ...but a key file must not be readable by them
        assert_eq!(
            only_trusted(Who::System, Some(&stock), ANY),
            Err("writable")
        );
        // Users may write: refused
        let users_modify = e(ACCESS_ALLOWED, 0, 0x0013_01bf, Who::Other);
        assert_eq!(
            only_trusted(
                Who::Administrators,
                Some(&[system_full, users_modify]),
                FILLS_FOLDER
            ),
            Err("writable")
        );
        // A right that only adds a subfolder is no change of the folder on
        // the way (C:\ gives it to Authenticated Users)
        let add_sub = e(ACCESS_ALLOWED, 0, FILE_ADD_SUBDIRECTORY, Who::Other);
        assert_eq!(
            only_trusted(Who::System, Some(&[add_sub]), CHANGES_FOLDER),
            Ok(())
        );
        assert_eq!(
            only_trusted(Who::System, Some(&[add_sub]), FILLS_FOLDER),
            Err("writable")
        );
    }

    #[test]
    fn inherit_only_and_denied_entries_and_creator_owner() {
        let full = 0x001f_01ff;
        // CREATOR OWNER's entry applies to what someone makes inside, not
        // to the folder
        let creator_owner_inherit = e(ACCESS_ALLOWED, INHERIT_ONLY | 0x03, full, Who::Other);
        assert_eq!(
            only_trusted(Who::System, Some(&[creator_owner_inherit]), FILLS_FOLDER),
            Ok(())
        );
        // The same entry applying to the object itself is someone else's
        // write
        let creator_owner_here = e(ACCESS_ALLOWED, 0x03, full, Who::Other);
        assert_eq!(
            only_trusted(Who::System, Some(&[creator_owner_here]), FILLS_FOLDER),
            Err("writable")
        );
        // A denied entry takes rights away and is never a reason to refuse
        let deny_users = e(ACCESS_DENIED, 0, full, Who::Other);
        assert_eq!(
            only_trusted(Who::System, Some(&[deny_users]), FILLS_FOLDER),
            Ok(())
        );
        // An unknown SID with write is someone else
        let unknown = e(
            ACCESS_ALLOWED,
            0,
            GENERIC_WRITE,
            Who::of("S-1-5-21-1-2-3-1001"),
        );
        assert_eq!(
            only_trusted(Who::System, Some(&[unknown]), FILLS_FOLDER),
            Err("writable")
        );
    }

    #[test]
    fn a_list_it_cant_judge_is_refused() {
        // No list at all: everyone may do anything
        assert_eq!(
            only_trusted(Who::System, None, FILLS_FOLDER),
            Err("no_list")
        );
        // An object entry (type 5) or a callback entry (type 9)
        for kind in [5u8, 9] {
            let odd = e(kind, 0, 0, Who::System);
            assert_eq!(
                only_trusted(Who::System, Some(&[odd]), FILLS_FOLDER),
                Err("unknown_entry")
            );
        }
        // Even an empty list needs a trusted owner (the owner may always
        // change the list)
        for (owner, ok) in [
            (Who::System, true),
            (Who::Administrators, true),
            (Who::TrustedInstaller, true),
            (Who::Other, false),
        ] {
            assert_eq!(
                only_trusted(owner, Some(&[]), FILLS_FOLDER).is_ok(),
                ok,
                "{owner:?}"
            );
        }
        assert_eq!(Who::of(SYSTEM), Who::System);
        assert_eq!(Who::of(ADMINS), Who::Administrators);
        assert_eq!(Who::of(TRUSTED_INSTALLER), Who::TrustedInstaller);
        assert_eq!(Who::of("S-1-3-0"), Who::Other);
    }

    #[test]
    fn a_file_is_private_only_with_a_protected_list_of_the_trusted() {
        let full = 0x001f_01ff;
        let admins = [
            e(ACCESS_ALLOWED, 0, full, Who::System),
            e(ACCESS_ALLOWED, 0, full, Who::Administrators),
        ];
        assert_eq!(
            private_file(Who::Administrators, true, Some(&admins)),
            Ok(())
        );
        // The same entries inherited from the folder: not as NeoDesk
        // writes it (the MSI's and a package upgrade's files)
        let inherited = [
            e(ACCESS_ALLOWED, 0x10, full, Who::System),
            e(ACCESS_ALLOWED, 0x10, full, Who::Administrators),
        ];
        assert_eq!(
            private_file(Who::Administrators, false, Some(&inherited)),
            Err("inherited")
        );
        // Protected, but someone else may read it
        let users_read = [admins[0], e(ACCESS_ALLOWED, 0, 0x0012_00a9, Who::Other)];
        assert_eq!(
            private_file(Who::Administrators, true, Some(&users_read)),
            Err("writable")
        );
        assert_eq!(private_file(Who::Other, true, Some(&admins)), Err("owner"));
    }

    #[test]
    fn msiexec_exit_codes() {
        assert_eq!(msi_exit(Some(0)), Msi::Done);
        assert_eq!(msi_exit(Some(3010)), Msi::RestartNeeded);
        assert_eq!(msi_exit(Some(1641)), Msi::Restarting);
        assert_eq!(msi_exit(Some(1605)), Msi::NotInstalled);
        assert_eq!(msi_exit(Some(1618)), Msi::Busy);
        assert_eq!(msi_exit(Some(1603)), Msi::Failed);
        assert_eq!(msi_exit(None), Msi::Failed);
        assert!(msi_sentence(Some(3010)).contains("restart of Windows is needed"));
        assert!(msi_sentence(Some(1618)).contains("Another installation"));
        assert!(msi_sentence(Some(1641)).contains("1641"));
        assert!(msi_sentence(Some(1603)).contains("1603"));
    }
}
