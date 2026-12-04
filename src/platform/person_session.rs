//! The Windows session of the person signed in to this computer, as the
//! server process and the service see it (neodeskapp/neodesk#821).
//!
//! The service runs the server process in the console session while that
//! session is active (platform/windows.cc get_current_session), also when
//! it only shows the sign-in screen because the person moved their session
//! to Remote Desktop. The viewer then sees the sign-in screen, and the parts
//! that tell the person about a session (the connection window with its
//! notification and bar, the tray) belong in the person's session, not in
//! the one the server serves.
//!
//! Std only, so the rules test without the rest of the app.

/// Whether `user`, the account Windows names for a session, is a person:
/// the sign-in screen has none, or SYSTEM.
pub fn signed_in(user: &str) -> bool {
    let user = user.trim();
    !user.is_empty() && !user.eq_ignore_ascii_case("SYSTEM")
}

/// The session in which the person at this computer hears about the
/// sessions of a server process that runs in `own`, where `own_user` is
/// signed in, with `active` the active sessions and who is signed in to
/// each:
///
/// - `own` when someone is signed in there: the usual case.
/// - When `own` shows the sign-in screen: the one other session with a
///   person in it, the person who works over Remote Desktop.
/// - None when nobody is signed in, or more than one person is (a
///   terminal server): there is no telling whose computer it is.
///
/// Session 0 holds the services and never a person.
pub fn person_session(own: u32, own_user: &str, active: &[(u32, String)]) -> Option<u32> {
    if signed_in(own_user) {
        return Some(own);
    }
    let mut people = active
        .iter()
        .filter(|(sid, user)| *sid != own && *sid != 0 && signed_in(user))
        .map(|(sid, _)| *sid);
    let person = people.next()?;
    if people.any(|sid| sid != person) {
        return None;
    }
    Some(person)
}

/// The person's session when it is another one than `own`, the session
/// the server serves: [`person_session`] without the usual case.
pub fn person_session_beside(own: u32, own_user: &str, active: &[(u32, String)]) -> Option<u32> {
    person_session(own, own_user, active).filter(|sid| *sid != own)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sessions(list: &[(u32, &str)]) -> Vec<(u32, String)> {
        list.iter().map(|(sid, user)| (*sid, user.to_string())).collect()
    }

    #[test]
    fn a_person_at_the_console_hears_about_it_there() {
        let active = sessions(&[(1, "tester")]);
        assert_eq!(person_session(1, "tester", &active), Some(1));
        assert_eq!(person_session_beside(1, "tester", &active), None);
        // Locked: still the person's session
        assert_eq!(person_session(1, "tester", &sessions(&[(1, "tester"), (2, "")])), Some(1));
    }

    /// neodesk#821: tester moved their session 1 to Remote Desktop; the
    /// console got session 3 with the sign-in screen, and the service runs
    /// the server process there.
    #[test]
    fn the_sign_in_screen_sends_it_to_the_person_on_remote_desktop() {
        let active = sessions(&[(3, ""), (1, "tester")]);
        assert_eq!(person_session(3, "", &active), Some(1));
        assert_eq!(person_session_beside(3, "", &active), Some(1));
        // Windows names SYSTEM for the sign-in screen's processes as well
        assert_eq!(person_session(3, "SYSTEM", &active), Some(1));
        assert_eq!(person_session(3, " system ", &active), Some(1));
    }

    #[test]
    fn nobody_signed_in_hears_nothing() {
        assert_eq!(person_session(1, "", &sessions(&[(1, "")])), None);
        assert_eq!(person_session(1, "", &[]), None);
        // Session 0 is the services'
        assert_eq!(person_session(1, "", &sessions(&[(0, "tester")])), None);
    }

    #[test]
    fn several_people_elsewhere_leave_it_open() {
        let active = sessions(&[(3, ""), (1, "tester"), (2, "sam")]);
        assert_eq!(person_session(3, "", &active), None);
        // The same session listed twice is still one person
        let twice = sessions(&[(3, ""), (1, "tester"), (1, "tester")]);
        assert_eq!(person_session(3, "", &twice), Some(1));
    }
}
