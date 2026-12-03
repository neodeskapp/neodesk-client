//! `--assign --token <token>`: gives this computer a strategy or a note on
//! the server, with an administrator's access token.
//!
//! The server takes one assignment per call at
//! `POST <api server>/api/devices/<id>/assign` with `{"type", "value"}`;
//! it knows the types `strategy_name` and `note`. The other options of
//! RustDesk Server Pro's `--assign` (users, address books, device groups,
//! device names) have no route on a NeoDesk server and are refused before
//! anything is sent.
//!
//! Std only, so the tests run alone: `rustc --edition 2021 --test src/cli_assign.rs`.

/// The options the server takes, each with its assignment type.
pub const SUPPORTED: [(&str, &str); 2] = [("--strategy_name", "strategy_name"), ("--note", "note")];

/// Options of RustDesk Server Pro's `--assign` a NeoDesk server has no
/// assignment for.
pub const UNSUPPORTED: [&str; 9] = [
    "--user_name",
    "--address_book_name",
    "--address_book_tag",
    "--address_book_alias",
    "--address_book_password",
    "--address_book_note",
    "--device_group_name",
    "--device_username",
    "--device_name",
];

/// The address of the assign route for the computer `id`.
pub fn url(api_server: &str, id: &str) -> String {
    format!(
        "{}/api/devices/{}/assign",
        api_server.trim_end_matches('/'),
        id
    )
}

/// The value after `flag` in `args`, if there is one.
fn value_of(args: &[String], flag: &str) -> Option<String> {
    let pos = args.iter().position(|a| a == flag)?;
    args.get(pos + 1).cloned()
}

/// The assignments `args` ask for, as (type, value) in a fixed order, or
/// the message to print when they ask for nothing the server takes.
pub fn assignments(args: &[String]) -> Result<Vec<(&'static str, String)>, String> {
    let unsupported: Vec<&str> = UNSUPPORTED
        .iter()
        .copied()
        .filter(|flag| args.iter().any(|a| a == flag))
        .collect();
    if !unsupported.is_empty() {
        return Err(format!(
            "A NeoDesk server can't assign {} from the command line. Use the console, or --strategy_name and --note here.",
            unsupported.join(", ")
        ));
    }
    let list: Vec<(&'static str, String)> = SUPPORTED
        .iter()
        .filter_map(|(flag, kind)| value_of(args, flag).map(|v| (*kind, v)))
        .collect();
    if list.is_empty() {
        return Err("Add at least one of --strategy_name <name> and --note <text>.".to_owned());
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn posts_to_the_servers_assign_route_with_the_id() {
        assert_eq!(
            url("https://desk.example.com:21121", "123456789"),
            "https://desk.example.com:21121/api/devices/123456789/assign"
        );
        assert_eq!(
            url("https://desk.example.com/", "123456789"),
            "https://desk.example.com/api/devices/123456789/assign"
        );
    }

    #[test]
    fn strategy_and_note_become_one_assignment_each() {
        let got = assignments(&args(&[
            "--assign",
            "--token",
            "t",
            "--note",
            "front desk",
            "--strategy_name",
            "Kiosk",
        ]))
        .unwrap();
        assert_eq!(
            got,
            vec![
                ("strategy_name", "Kiosk".to_owned()),
                ("note", "front desk".to_owned())
            ]
        );
    }

    #[test]
    fn options_the_server_has_no_assignment_for_are_refused() {
        let err = assignments(&args(&[
            "--assign",
            "--token",
            "t",
            "--user_name",
            "anna",
            "--note",
            "x",
            "--device_group_name",
            "g",
        ]))
        .unwrap_err();
        assert!(err.contains("--user_name, --device_group_name"), "{err}");
    }

    #[test]
    fn nothing_to_assign_is_refused() {
        assert!(assignments(&args(&["--assign", "--token", "t"])).is_err());
        // a flag at the end without its value assigns nothing
        assert!(assignments(&args(&["--assign", "--token", "t", "--note"])).is_err());
    }
}
