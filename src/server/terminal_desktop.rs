//! What a Linux terminal session hears when its server may not open a
//! terminal of its account (platform/linux/terminal.rs decides).
//!
//! Std only, so the tests run alone:
//! `rustc --edition 2021 --test src/server/terminal_desktop.rs`.

/// The refusal when the server is root and its root desktop is not the
/// active local session (a login screen, a logout, another session).
pub(crate) const DESKTOP_REQUIRED: &str =
    "Remote terminal access requires an active desktop session";

/// The refusal when the session could not be checked.
pub(crate) const CHECK_FAILED: &str = "Failed to get user token.";

/// The error the terminal session gets, or `None` when it may open.
pub(crate) fn session_check_error<E>(allowed: &Result<bool, E>) -> Option<&'static str> {
    match allowed {
        Ok(true) => None,
        Ok(false) => Some(DESKTOP_REQUIRED),
        Err(_) => Some(CHECK_FAILED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_allowed_session_opens_a_terminal() {
        assert_eq!(session_check_error::<()>(&Ok(true)), None);
        assert_eq!(session_check_error::<()>(&Ok(false)), Some(DESKTOP_REQUIRED));
        assert_eq!(session_check_error(&Err("logind unavailable")), Some(CHECK_FAILED));
    }
}
