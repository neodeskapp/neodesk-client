//! Whether NeoDesk may take stock RustDesk's rustdesk:// link scheme. The
//! owner's rule: NeoDesk always has its own neodesk:// scheme, and takes
//! rustdesk:// only on a computer without stock RustDesk, never away from
//! another program.
//!
//! This file uses nothing but std, so its tests also run on their own:
//! `rustc --edition 2021 --test src/platform/windows/link_schemes.rs`.

/// The program an open command starts: the quoted first part, or the text
/// up to the first space.
pub fn command_program(command: &str) -> &str {
    let command = command.trim_start();
    match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(""),
        None => command.split_whitespace().next().unwrap_or(""),
    }
}

/// True when an open command starts a NeoDesk executable: the installed
/// neodesk.exe, or a setup or portable file such as
/// NeoDesk-Setup-host-CODE.exe or neodesk-1.5.0-x86_64.exe.
pub fn starts_neodesk(command: &str) -> bool {
    let program = command_program(command);
    let file = program
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    file.starts_with("neodesk") && file.ends_with(".exe")
}

/// May NeoDesk register rustdesk:// for itself? `handlers` are the open
/// commands registered for rustdesk:// now (the computer's and the user's),
/// `stock_installed` whether stock RustDesk is installed.
pub fn may_claim_rustdesk_scheme(handlers: &[String], stock_installed: bool) -> bool {
    !stock_installed
        && handlers
            .iter()
            .all(|command| command.trim().is_empty() || starts_neodesk(command))
}

/// What a start of the client does with this user's neodesk:// entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserSchemeEntry {
    /// Point it at this program: a portable or setup file has no other.
    Write,
    /// Remove it: the computer's entry starts this installed client, and a
    /// user entry would outlive the uninstall, which runs as SYSTEM and
    /// can't reach it.
    Remove,
    /// Leave it as it is.
    Leave,
}

/// `installed_exe` is the installed client's exe when this process is it,
/// None for a portable or setup file; `machine` and `user` are the open
/// commands of neodesk:// for the computer and for this user.
pub fn user_scheme_entry(
    installed_exe: Option<&str>,
    machine: Option<&str>,
    user: Option<&str>,
) -> UserSchemeEntry {
    let normal = |path: &str| path.trim().replace('/', "\\").to_lowercase();
    match installed_exe {
        Some(exe)
            if !normal(exe).is_empty()
                && machine.map_or(false, |m| normal(command_program(m)) == normal(exe)) =>
        {
            // Another program's entry stays; NeoDesk's own goes, also one a
            // portable file left
            if user.map_or(false, starts_neodesk) {
                UserSchemeEntry::Remove
            } else {
                UserSchemeEntry::Leave
            }
        }
        _ => UserSchemeEntry::Write,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INSTALLED: &str = r"C:\Program Files\NeoDesk Desktop\neodesk.exe";

    /// An MSI uninstall left this user's neodesk:// pointing at the removed
    /// neodesk.exe, so links started nothing.
    #[test]
    fn the_installed_client_leaves_neodesk_links_to_the_computers_entry() {
        let machine = Some(NEODESK);
        assert_eq!(
            user_scheme_entry(Some(INSTALLED), machine, Some(NEODESK)),
            UserSchemeEntry::Remove
        );
        assert_eq!(
            user_scheme_entry(Some(INSTALLED), machine, None),
            UserSchemeEntry::Leave
        );
        // What a portable file wrote earlier goes too
        let portable = r#""C:\Users\ann\AppData\Local\neodesk\neodesk.exe" "%1""#;
        assert_eq!(
            user_scheme_entry(Some(INSTALLED), machine, Some(portable)),
            UserSchemeEntry::Remove
        );
        // Another program's entry stays
        let other = r#""C:\Tools\other.exe" "%1""#;
        assert_eq!(
            user_scheme_entry(Some(INSTALLED), machine, Some(other)),
            UserSchemeEntry::Leave
        );
    }

    #[test]
    fn a_portable_or_unregistered_client_writes_its_own_entry() {
        assert_eq!(user_scheme_entry(None, Some(NEODESK), None), UserSchemeEntry::Write);
        assert_eq!(user_scheme_entry(None, None, Some(NEODESK)), UserSchemeEntry::Write);
        // Installed, but the computer's entry is missing or starts another exe
        assert_eq!(user_scheme_entry(Some(INSTALLED), None, None), UserSchemeEntry::Write);
        assert_eq!(
            user_scheme_entry(Some(INSTALLED), Some(NEODESK_OLD), Some(NEODESK)),
            UserSchemeEntry::Write
        );
    }

    const RUSTDESK: &str = r#""C:\Program Files\RustDesk\RustDesk.exe" "%1""#;
    const NEODESK: &str = r#""C:\Program Files\NeoDesk Desktop\neodesk.exe" "%1""#;
    const NEODESK_OLD: &str = r#""C:\Program Files\NeoDesk Client\neodesk.exe" "%1""#;
    const NEODESK_SETUP: &str =
        r#""C:\Users\Zoë\Downloads\NeoDesk-Setup-10.10.10.74_5000_http-P373YZ3F.exe" "%1""#;

    fn handlers(commands: &[&str]) -> Vec<String> {
        commands.iter().map(|c| c.to_string()).collect()
    }

    #[test]
    fn no_handler_and_no_rustdesk_lets_neodesk_take_it() {
        assert!(may_claim_rustdesk_scheme(&handlers(&[]), false));
        // A key without an open command is no handler either.
        assert!(may_claim_rustdesk_scheme(&handlers(&["", "  "]), false));
    }

    #[test]
    fn a_handler_that_starts_rustdesk_stays() {
        assert!(!may_claim_rustdesk_scheme(&handlers(&[RUSTDESK]), false));
        assert!(!may_claim_rustdesk_scheme(&handlers(&[RUSTDESK]), true));
        // Even when this user's entry still starts NeoDesk.
        assert!(!may_claim_rustdesk_scheme(
            &handlers(&[NEODESK, RUSTDESK]),
            false
        ));
    }

    #[test]
    fn a_handler_that_starts_neodesk_is_kept_up_to_date() {
        assert!(may_claim_rustdesk_scheme(&handlers(&[NEODESK]), false));
        assert!(may_claim_rustdesk_scheme(
            &handlers(&[NEODESK_SETUP, NEODESK]),
            false
        ));
    }

    #[test]
    fn installed_rustdesk_without_a_handler_keeps_the_scheme_for_itself() {
        assert!(!may_claim_rustdesk_scheme(&handlers(&[]), true));
        assert!(!may_claim_rustdesk_scheme(&handlers(&[NEODESK]), true));
    }

    #[test]
    fn another_program_keeps_its_handler() {
        for other in [
            r#""C:\Program Files\Acme Support\acme.exe" "%1""#,
            r"C:\Tools\rustdesk.exe %1",
            r#""C:\Program Files\NeoDeskless\other.exe" "%1""#,
        ] {
            assert!(
                !may_claim_rustdesk_scheme(&handlers(&[other]), false),
                "{other}"
            );
        }
    }

    #[test]
    fn neodesk_programs_are_told_apart_from_others() {
        for ours in [
            NEODESK,
            NEODESK_OLD,
            NEODESK_SETUP,
            r"C:\nd\NEODESK.EXE %1",
            r#""D:\neodesk-1.5.0-x86_64.exe" "%1""#,
        ] {
            assert!(starts_neodesk(ours), "{ours}");
        }
        for other in [
            RUSTDESK,
            "",
            r#""C:\NeoDesk\rustdesk.exe" "%1""#,
            r"C:\NeoDesk Desktop\x.exe %1",
        ] {
            assert!(!starts_neodesk(other), "{other}");
        }
        assert_eq!(
            command_program(NEODESK),
            r"C:\Program Files\NeoDesk Desktop\neodesk.exe"
        );
        assert_eq!(command_program(r"C:\x\neodesk.exe %1"), r"C:\x\neodesk.exe");
    }
}
