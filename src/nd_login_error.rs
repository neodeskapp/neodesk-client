//! The title of the dialog a refused login shows in the viewer, for the
//! refusals that come as plain text in the login response.
//!
//! A computer whose recording rule is "always" refuses a session that can't
//! be recorded with a text that starts with [`RECORDING_REFUSAL`]
//! (hbbs_http::recording_rule). That isn't a sign-in problem, so its dialog
//! is titled "Recording can't start", not "Sign-in error". Std only, so
//! `rustc --test` runs the tests alone.

/// How every refusal under the recording rule "always" starts, before the
/// reason ("the recording can't start: ...", "the server stopped taking the
/// recording: ...").
pub const RECORDING_REFUSAL: &str = "This session must be recorded, and ";

/// The title key of a refused login's dialog with the text `err`.
pub fn title(err: &str) -> &'static str {
    if err.starts_with(RECORDING_REFUSAL) {
        "nd-recording-refused-title"
    } else {
        "Login Error"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_refusal_is_no_sign_in_error() {
        assert_eq!(
            title("This session must be recorded, and the recording can't start: The recording storage is full."),
            "nd-recording-refused-title"
        );
        assert_eq!(
            title("This session must be recorded, and the recording can't start. Ask an administrator to check the recording storage."),
            "nd-recording-refused-title"
        );
        assert_eq!(title("Wrong Password"), "Login Error");
        assert_eq!(title("Connection not allowed"), "Login Error");
        assert_eq!(title(""), "Login Error");
    }
}
