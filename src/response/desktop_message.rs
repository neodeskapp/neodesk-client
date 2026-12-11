//! The message window of the response action `response.message` on a
//! Linux desktop (neodeskapp/neodesk#977): the desktop's own dialog tool
//! shows it in the signed-in person's session, zenity (GNOME and most
//! others) or else kdialog (KDE). Windows uses the system's message box
//! from the service (actions.rs).
//!
//! The text is shown as it came: zenity gets `--no-markup`, kdialog the
//! text with its HTML characters written as entities, so nothing in it
//! turns into markup or a link.
//!
//! This file uses nothing but std, so its tests also run on their own:
//! `rustc --edition 2021 --test src/response/desktop_message.rs`.

/// A dialog tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Zenity,
    Kdialog,
}

impl Tool {
    pub fn program(self) -> &'static str {
        match self {
            Tool::Zenity => "zenity",
            Tool::Kdialog => "kdialog",
        }
    }
}

/// The tool to use: zenity when `installed` says it is there, else
/// kdialog, else none (the device then lists no message capability).
pub fn pick(installed: impl Fn(&str) -> bool) -> Option<Tool> {
    [Tool::Zenity, Tool::Kdialog].into_iter().find(|t| installed(t.program()))
}

/// The arguments after the program that show `body` under `title` until
/// OK or `wait_seconds`.
pub fn args(tool: Tool, title: &str, body: &str, wait_seconds: u64) -> Vec<String> {
    match tool {
        Tool::Zenity => vec![
            "--info".to_owned(),
            "--no-markup".to_owned(),
            "--width=420".to_owned(),
            format!("--title={title}"),
            format!("--text={body}"),
            format!("--timeout={wait_seconds}"),
        ],
        // kdialog has no time limit: the caller ends it after wait_seconds
        Tool::Kdialog => vec![
            "--title".to_owned(),
            title.to_owned(),
            "--msgbox".to_owned(),
            format!("<qt>{}</qt>", entities(body).replace('\n', "<br>")),
        ],
    }
}

/// `text` with `& < > " '` as HTML entities.
fn entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// How a window ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Closed {
    Ok,
    TimedOut,
    Failed(String),
}

/// How the window ended, by the tool's exit code (None: it ended by a
/// signal) and whether the caller ended it at the time limit.
pub fn closed(tool: Tool, code: Option<i32>, ended_at_limit: bool) -> Closed {
    if ended_at_limit {
        return Closed::TimedOut;
    }
    match (tool, code) {
        (_, Some(0)) => Closed::Ok,
        (Tool::Zenity, Some(5)) => Closed::TimedOut,
        (_, Some(1)) => Closed::Failed("The window closed without OK.".to_owned()),
        (_, Some(code)) => Closed::Failed(format!("The window could not be shown ({} exited with {code}).", tool.program())),
        (_, None) => Closed::Failed(format!("{} was stopped.", tool.program())),
    }
}

/// The variables of the person's graphical session the tool needs, from
/// what the service found (empty values left out).
pub fn session_env(uid: &str, display: &str, xauth: &str, wayland: &str, dbus: &str) -> Vec<(&'static str, String)> {
    [
        ("DISPLAY", display.to_owned()),
        ("XAUTHORITY", xauth.to_owned()),
        ("WAYLAND_DISPLAY", wayland.to_owned()),
        ("DBUS_SESSION_BUS_ADDRESS", dbus.to_owned()),
        ("XDG_RUNTIME_DIR", if uid.is_empty() { String::new() } else { format!("/run/user/{uid}") }),
    ]
    .into_iter()
    .filter(|(_, v)| !v.is_empty())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zenity_first_then_kdialog_then_none() {
        assert_eq!(pick(|_| true), Some(Tool::Zenity));
        assert_eq!(pick(|p| p == "kdialog"), Some(Tool::Kdialog));
        assert_eq!(pick(|_| false), None);
    }

    /// The text is never markup: a link or a tag in it shows as typed.
    #[test]
    fn the_text_shows_as_it_came() {
        let body = "From your IT\n\nSee <b>this</b> & <a href='x'>that</a>";
        let z = args(Tool::Zenity, "Update", body, 60);
        assert!(z.contains(&"--no-markup".to_owned()));
        assert!(z.contains(&format!("--text={body}")));
        assert!(z.contains(&"--timeout=60".to_owned()));
        assert!(z.contains(&"--title=Update".to_owned()));
        let k = args(Tool::Kdialog, "Update", body, 60);
        assert_eq!(&k[..3], ["--title", "Update", "--msgbox"]);
        assert_eq!(
            k[3],
            "<qt>From your IT<br><br>See &lt;b&gt;this&lt;/b&gt; &amp; &lt;a href=&#39;x&#39;&gt;that&lt;/a&gt;</qt>"
        );
    }

    #[test]
    fn the_end_of_the_window_reads_as_ok_time_or_failure() {
        assert_eq!(closed(Tool::Zenity, Some(0), false), Closed::Ok);
        assert_eq!(closed(Tool::Zenity, Some(5), false), Closed::TimedOut);
        assert_eq!(closed(Tool::Kdialog, Some(5), false), Closed::Failed("The window could not be shown (kdialog exited with 5).".to_owned()));
        assert_eq!(closed(Tool::Kdialog, None, true), Closed::TimedOut);
        assert!(matches!(closed(Tool::Zenity, Some(1), false), Closed::Failed(_)));
        assert!(matches!(closed(Tool::Zenity, None, false), Closed::Failed(_)));
    }

    #[test]
    fn the_session_env_leaves_out_what_is_unknown() {
        assert_eq!(
            session_env("1000", ":0", "/run/user/1000/gdm/Xauthority", "", ""),
            vec![
                ("DISPLAY", ":0".to_owned()),
                ("XAUTHORITY", "/run/user/1000/gdm/Xauthority".to_owned()),
                ("XDG_RUNTIME_DIR", "/run/user/1000".to_owned())
            ]
        );
        assert!(session_env("", "", "", "", "").is_empty());
    }
}
