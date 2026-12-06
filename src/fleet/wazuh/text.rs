//! The texts of the Wazuh agent job that need no I/O: NeoDesk's block in
//! the agent's `ossec.conf`, the `client.keys` line, the agent's state
//! file and version files, and the checks of every value that goes into
//! them. Standard library only, so its tests run with
//! `rustc --edition 2021 --test src/fleet/wazuh/text.rs`.

use std::fmt::Write as _;

/// The first line of NeoDesk's block. A line that starts with
/// [`BEGIN_PREFIX`] begins it, [`END`] ends it.
pub const BEGIN: &str =
    "<!-- NeoDesk begin: written by NeoDesk and replaced as a whole on every change -->";
pub const BEGIN_PREFIX: &str = "<!-- NeoDesk begin";
pub const END: &str = "<!-- NeoDesk end -->";

/// The label keys the block writes, in this order.
pub const LABEL_KEYS: [&str; 3] = ["neodesk.device_id", "neodesk.url", "neodesk.org"];

/// What goes into the block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub address: String,
    pub port: u16,
    pub protocol: String,
    /// Values of [`LABEL_KEYS`], in that order; an empty one is left out
    pub labels: [String; 3],
    /// The device audit file the agent reads; None writes no localfile
    pub audit_file: Option<String>,
}

/// Why a value can't go into the agent's configuration.
#[derive(Debug, PartialEq, Eq)]
pub struct Invalid(pub &'static str);

/// A manager address: a DNS name or an IPv4 or IPv6 address.
pub fn check_address(address: &str) -> Result<(), Invalid> {
    if address.parse::<std::net::IpAddr>().is_ok() {
        return Ok(());
    }
    let name = address.strip_suffix('.').unwrap_or(address);
    let ok = !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
    if ok {
        Ok(())
    } else {
        Err(Invalid("manager.address"))
    }
}

/// A label value: at most 256 characters, no control characters and no
/// character XML gives a meaning. Wazuh's XML reader decodes no entities,
/// so an escaped value would reach the alerts escaped: such values are
/// refused instead.
pub fn check_label(value: &str) -> Result<(), Invalid> {
    if value.chars().count() > 256
        || value
            .chars()
            .any(|c| c.is_control() || "<>&\"'".contains(c))
    {
        return Err(Invalid("labels"));
    }
    Ok(())
}

/// A path for `<location>`: absolute, one line, no XML characters.
pub fn check_location(path: &str) -> Result<(), Invalid> {
    let absolute = path.starts_with('/') || path.get(1..3) == Some(":\\");
    if !absolute || path.len() > 512 || path.chars().any(|c| c.is_control() || "<>&\"'".contains(c))
    {
        return Err(Invalid("audit_file"));
    }
    Ok(())
}

/// `value` with the five XML characters escaped. The checks above refuse
/// them, so this changes nothing for a value that passed; it stays as a
/// second guard.
pub fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

impl Block {
    /// Checks every value.
    pub fn check(&self) -> Result<(), Invalid> {
        check_address(&self.address)?;
        if self.port == 0 {
            return Err(Invalid("manager.port"));
        }
        if self.protocol != "tcp" && self.protocol != "udp" {
            return Err(Invalid("manager.protocol"));
        }
        for value in &self.labels {
            check_label(value)?;
        }
        if let Some(path) = &self.audit_file {
            check_location(path)?;
        }
        Ok(())
    }

    /// The block's text with `newline` between lines, ending in one.
    pub fn render(&self, newline: &str) -> String {
        let mut lines: Vec<String> = vec![
            BEGIN.to_owned(),
            "<ossec_config>".to_owned(),
            "  <client>".to_owned(),
            "    <server>".to_owned(),
            format!("      <address>{}</address>", xml_escape(&self.address)),
            format!("      <port>{}</port>", self.port),
            format!("      <protocol>{}</protocol>", xml_escape(&self.protocol)),
            "    </server>".to_owned(),
            "    <enrollment>".to_owned(),
            "      <enabled>no</enabled>".to_owned(),
            "    </enrollment>".to_owned(),
            "  </client>".to_owned(),
        ];
        let labels: Vec<(&str, &String)> = LABEL_KEYS
            .iter()
            .copied()
            .zip(self.labels.iter())
            .filter(|(_, value)| !value.is_empty())
            .collect();
        if !labels.is_empty() {
            lines.push("  <labels>".to_owned());
            for (key, value) in labels {
                lines.push(format!(
                    "    <label key=\"{key}\">{}</label>",
                    xml_escape(value)
                ));
            }
            lines.push("  </labels>".to_owned());
        }
        if let Some(path) = &self.audit_file {
            lines.push("  <localfile>".to_owned());
            lines.push(format!("    <location>{}</location>", xml_escape(path)));
            lines.push("    <log_format>json</log_format>".to_owned());
            lines.push("    <only-future-events>no</only-future-events>".to_owned());
            lines.push("  </localfile>".to_owned());
        }
        lines.push("</ossec_config>".to_owned());
        lines.push(END.to_owned());
        let mut out = lines.join(newline);
        out.push_str(newline);
        out
    }
}

/// Where NeoDesk's block is in a configuration: the byte range from the
/// start of its first line to the end of its last line (with its line
/// break). None when there is no block.
pub fn find_block(conf: &str) -> Result<Option<(usize, usize)>, Invalid> {
    let starts: Vec<usize> = line_starts(conf)
        .filter(|&at| {
            conf[at..]
                .trim_start_matches([' ', '\t'])
                .starts_with(BEGIN_PREFIX)
        })
        .collect();
    match starts.len() {
        0 => {
            if line_starts(conf)
                .any(|at| conf[at..].trim_start_matches([' ', '\t']).starts_with(END))
            {
                // An end without a begin: someone edited the block
                return Err(Invalid("block_damaged"));
            }
            Ok(None)
        }
        1 => {
            let start = starts[0];
            let end_line = line_starts(conf)
                .filter(|&at| at > start)
                .find(|&at| conf[at..].trim_start_matches([' ', '\t']).starts_with(END))
                .ok_or(Invalid("block_damaged"))?;
            if line_starts(conf)
                .filter(|&at| at > end_line)
                .any(|at| conf[at..].trim_start_matches([' ', '\t']).starts_with(END))
            {
                return Err(Invalid("block_damaged"));
            }
            let end = conf[end_line..]
                .find('\n')
                .map(|n| end_line + n + 1)
                .unwrap_or(conf.len());
            Ok(Some((start, end)))
        }
        _ => Err(Invalid("block_damaged")),
    }
}

fn line_starts(text: &str) -> impl Iterator<Item = usize> + '_ {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .filter(move |&at| at < text.len())
}

/// The line break the file uses: CRLF when its first line ends in one.
pub fn newline_of(conf: &str) -> &'static str {
    match conf.find('\n') {
        Some(at) if at > 0 && conf.as_bytes()[at - 1] == b'\r' => "\r\n",
        _ => "\n",
    }
}

/// The configuration with `block` in place of NeoDesk's block, or after
/// the rest when it has none. Nothing outside the block changes. Returns
/// None when the text would stay the same.
pub fn with_block(conf: &str, block: &Block) -> Result<Option<String>, Invalid> {
    block.check()?;
    let newline = newline_of(conf);
    let text = block.render(newline);
    let out = match find_block(conf)? {
        Some((start, end)) => {
            let mut out = String::with_capacity(conf.len() + text.len());
            out.push_str(&conf[..start]);
            out.push_str(&text);
            out.push_str(&conf[end..]);
            out
        }
        None => {
            let mut out = conf.to_owned();
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(newline);
            }
            out.push_str(newline);
            out.push_str(&text);
            out
        }
    };
    Ok(if out == conf { None } else { Some(out) })
}

/// The first `<server>`'s address and port of a configuration: of
/// NeoDesk's block when it has one, else of the whole file.
pub fn manager_of(conf: &str) -> Option<String> {
    let scope = match find_block(conf) {
        Ok(Some((start, end))) => &conf[start..end],
        _ => conf,
    };
    let mut rest = scope;
    while let Some(at) = rest.find("<server>") {
        let after = &rest[at + "<server>".len()..];
        let server = &after[..after.find("</server>").unwrap_or(after.len())];
        if let Some(address) = element(server, "address") {
            if check_address(address).is_ok() {
                let port = element(server, "port")
                    .and_then(|p| p.parse::<u16>().ok())
                    .unwrap_or(1514);
                return Some(if address.contains(':') {
                    format!("[{address}]:{port}")
                } else {
                    format!("{address}:{port}")
                });
            }
        }
        rest = after;
    }
    None
}

fn element<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(text[start..end].trim())
}

// ---- client.keys

/// An agent id as Wazuh 4.x gives them.
pub fn is_agent_id(id: &str) -> bool {
    (3..=9).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// An agent name Wazuh takes.
pub fn is_agent_name(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// An enrolment key: 64 hex digits.
pub fn is_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The line of `client.keys` for an agent NeoDesk registered:
/// `<id> <name> any <key>` and a line break.
pub fn keys_line(id: &str, name: &str, key: &str) -> Result<String, Invalid> {
    if !is_agent_id(id) {
        return Err(Invalid("enrolment.agent_id"));
    }
    if !is_agent_name(name) {
        return Err(Invalid("enrolment.agent_name"));
    }
    if !is_key(key) {
        return Err(Invalid("enrolment.key"));
    }
    Ok(format!("{id} {name} any {key}\n"))
}

/// How many bytes of `client.keys` the report reads: an id of up to nine
/// digits and the space after it. The rest of the file, the key above
/// all, is never read for the report.
pub const KEYS_PREFIX: usize = 10;

/// The agent id of `client.keys`, read from `file`: the first field
/// when it is one Wazuh gives. At most [`KEYS_PREFIX`] bytes are read.
pub fn agent_id_from(file: impl std::io::Read) -> Option<String> {
    use std::io::Read as _;
    let mut prefix = Vec::with_capacity(KEYS_PREFIX);
    file.take(KEYS_PREFIX as u64)
        .read_to_end(&mut prefix)
        .ok()?;
    let end = prefix.iter().position(|&b| b == b' ')?;
    let id = std::str::from_utf8(&prefix[..end]).ok()?;
    is_agent_id(id).then(|| id.to_owned())
}

// ---- the agent's state file and versions

/// What the agent's state file says.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct State {
    pub status: String,
    pub last_keepalive: String,
    pub last_ack: String,
}

/// Reads `key='value'` lines of `wazuh-agentd.state`. Only the three
/// values NeoDesk shows are kept; each must look like what the agent
/// writes, or it is left empty.
pub fn parse_state(text: &str) -> State {
    let mut state = State::default();
    for line in text.lines() {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('\'');
        match key.trim() {
            "status" if matches!(value, "pending" | "connected" | "disconnected") => {
                state.status = value.to_owned()
            }
            "last_keepalive" if is_state_time(value) => state.last_keepalive = value.to_owned(),
            "last_ack" if is_state_time(value) => state.last_ack = value.to_owned(),
            _ => {}
        }
    }
    state
}

/// `YYYY-MM-DD hh:mm:ss`, as the agent writes its times.
pub fn is_state_time(value: &str) -> bool {
    let b = value.as_bytes();
    b.len() == 19
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b' ',
            13 | 16 => *c == b':',
            _ => c.is_ascii_digit(),
        })
}

/// A version `X.Y.Z`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// `X.Y.Z`, also `vX.Y.Z` and `Wazuh vX.Y.Z`.
pub fn parse_version(text: &str) -> Option<Version> {
    let text = text.trim();
    let text = text.strip_prefix("Wazuh ").unwrap_or(text);
    let text = text.strip_prefix('v').unwrap_or(text);
    let mut parts = text.split('.');
    let mut next = || -> Option<u32> {
        let part = parts.next()?;
        if part.is_empty() || part.len() > 4 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    };
    let version = Version(next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

/// The version of `VERSION.json` (4.12 and later): its `"version"`
/// member.
pub fn version_of_json(text: &str) -> Option<Version> {
    let at = text.find("\"version\"")? + "\"version\"".len();
    let rest = text[at..]
        .trim_start()
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')?;
    parse_version(&rest[..rest.find('"')?])
}

/// The version of the `VERSION="v4.10.5"` line of `bin/wazuh-control`
/// (Linux agents before 4.12).
pub fn version_of_control(text: &str) -> Option<Version> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix("VERSION="))
        .and_then(|value| parse_version(value.trim().trim_matches('"')))
}

/// The version of the `VERSION` file of Windows agents before 4.12
/// (`v4.10.5`).
pub fn version_of_file(text: &str) -> Option<Version> {
    parse_version(text.lines().next()?)
}

/// `value` cut to `max` characters, for texts in a result.
pub fn cut(value: &str, max: usize) -> String {
    let mut out = String::new();
    for (n, c) in value.chars().enumerate() {
        if n == max {
            let _ = write!(out, "…");
            break;
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const STOCK_LINUX: &str = "<!--\n  Wazuh - Agent - Default configuration for debian 12\n-->\n\n<ossec_config>\n  <client>\n    <server>\n      <address>10.219.0.10</address>\n      <port>1514</port>\n      <protocol>tcp</protocol>\n    </server>\n  </client>\n</ossec_config>\n";

    fn block() -> Block {
        Block {
            address: "wazuh.example.com".to_owned(),
            port: 1514,
            protocol: "tcp".to_owned(),
            labels: [
                "123456789".to_owned(),
                "https://desk.example.com/devices?open=123456789".to_owned(),
                "org-1".to_owned(),
            ],
            audit_file: Some("/var/lib/neodesk-audit/device-audit.json".to_owned()),
        }
    }

    #[test]
    fn the_block_goes_after_the_rest_and_a_second_run_changes_nothing() {
        let once = with_block(STOCK_LINUX, &block())
            .unwrap()
            .expect("a change");
        assert!(once.starts_with(STOCK_LINUX), "the stock part changed");
        assert!(once.ends_with(&format!("{END}\n")));
        assert_eq!(once.matches(BEGIN).count(), 1);
        assert!(once.contains("<label key=\"neodesk.device_id\">123456789</label>"));
        assert!(once.contains("<location>/var/lib/neodesk-audit/device-audit.json</location>"));
        assert!(once.contains("<log_format>json</log_format>"));
        assert!(once.contains("<only-future-events>no</only-future-events>"));
        assert!(once.contains("<enabled>no</enabled>"));
        assert_eq!(
            with_block(&once, &block()).unwrap(),
            None,
            "a second run wrote"
        );
    }

    #[test]
    fn a_changed_block_is_replaced_as_a_whole_and_the_rest_stays() {
        let before = format!("{STOCK_LINUX}\n<!-- the admin's own -->\n");
        let once = with_block(&before, &block()).unwrap().unwrap();
        // The admin adds something after the block
        let edited = format!("{once}<ossec_config><syscheck/></ossec_config>\n");
        let mut other = block();
        other.address = "10.0.0.9".to_owned();
        other.labels[2] = String::new();
        other.audit_file = None;
        let twice = with_block(&edited, &other).unwrap().unwrap();
        let (start, end) = find_block(&twice).unwrap().unwrap();
        assert_eq!(
            &twice[..start],
            &edited[..find_block(&edited).unwrap().unwrap().0]
        );
        assert_eq!(&twice[end..], "<ossec_config><syscheck/></ossec_config>\n");
        let inside = &twice[start..end];
        assert!(inside.contains("<address>10.0.0.9</address>"));
        assert!(!inside.contains("wazuh.example.com"));
        assert!(!inside.contains("neodesk.org"), "an empty label stays out");
        assert!(!inside.contains("<localfile>"));
        assert_eq!(twice.matches(BEGIN_PREFIX).count(), 1);
    }

    #[test]
    fn crlf_files_get_a_crlf_block() {
        let windows = STOCK_LINUX.replace('\n', "\r\n");
        let out = with_block(&windows, &block()).unwrap().unwrap();
        assert!(
            !out.replace("\r\n", "").contains('\n'),
            "a bare LF in a CRLF file"
        );
        assert_eq!(with_block(&out, &block()).unwrap(), None);
    }

    #[test]
    fn a_damaged_block_is_not_guessed_at() {
        let once = with_block(STOCK_LINUX, &block()).unwrap().unwrap();
        let no_end = once.replace(END, "");
        assert_eq!(with_block(&no_end, &block()), Err(Invalid("block_damaged")));
        let two = format!("{once}{once}");
        assert_eq!(with_block(&two, &block()), Err(Invalid("block_damaged")));
        let no_begin = once.replace(BEGIN, "");
        assert_eq!(
            with_block(&no_begin, &block()),
            Err(Invalid("block_damaged"))
        );
    }

    #[test]
    fn markup_and_bad_addresses_never_reach_the_file() {
        for label in [
            "a<b",
            "x&y",
            "\"q\"",
            "it's",
            "line\nbreak",
            "</label><localfile>",
        ] {
            let mut b = block();
            b.labels[2] = label.to_owned();
            assert_eq!(
                with_block(STOCK_LINUX, &b),
                Err(Invalid("labels")),
                "{label:?}"
            );
        }
        let mut long = block();
        long.labels[0] = "x".repeat(257);
        assert!(with_block(STOCK_LINUX, &long).is_err());
        for address in [
            "",
            "wazuh example",
            "a..b",
            "-bad.example",
            "x</address>",
            "host:1514",
            "[::1]",
        ] {
            let mut b = block();
            b.address = address.to_owned();
            assert_eq!(
                with_block(STOCK_LINUX, &b),
                Err(Invalid("manager.address")),
                "{address:?}"
            );
        }
        for address in ["10.0.0.1", "fd00::5", "wazuh-1.lan", "wazuh."] {
            let mut b = block();
            b.address = address.to_owned();
            assert!(with_block(STOCK_LINUX, &b).is_ok(), "{address:?}");
        }
        let mut b = block();
        b.audit_file = Some("relative/path.json".to_owned());
        assert_eq!(with_block(STOCK_LINUX, &b), Err(Invalid("audit_file")));
        b.audit_file = Some("C:\\Program Files\\NeoDesk Audit\\device-audit.json".to_owned());
        assert!(with_block(STOCK_LINUX, &b).is_ok());
        assert_eq!(xml_escape("<a&b>\"'"), "&lt;a&amp;b&gt;&quot;&apos;");
    }

    #[test]
    fn the_manager_comes_from_the_block_first() {
        let once = with_block(STOCK_LINUX, &block()).unwrap().unwrap();
        assert_eq!(manager_of(STOCK_LINUX).as_deref(), Some("10.219.0.10:1514"));
        assert_eq!(manager_of(&once).as_deref(), Some("wazuh.example.com:1514"));
        let mut v6 = block();
        v6.address = "fd00::5".to_owned();
        v6.port = 1515;
        let out = with_block(STOCK_LINUX, &v6).unwrap().unwrap();
        assert_eq!(manager_of(&out).as_deref(), Some("[fd00::5]:1515"));
        // The installer's placeholder is no address
        assert_eq!(
            manager_of(
                "<ossec_config><client><server><address>MANAGER_IP</address></server></client>"
            ),
            None
        );
    }

    #[test]
    fn the_keys_line_takes_only_valid_values() {
        let key = "0123456789abcdef".repeat(4);
        assert_eq!(
            keys_line("017", "pc-01-123456789", &key).unwrap(),
            format!("017 pc-01-123456789 any {key}\n")
        );
        assert!(keys_line("17", "pc", &key).is_err());
        assert!(keys_line("0170000000", "pc", &key).is_err());
        assert!(keys_line("017", "pc 01", &key).is_err());
        assert!(keys_line("017", "pc\n002 x any y", &key).is_err());
        assert!(keys_line("017", "pc", &key[..63]).is_err());
        assert!(keys_line("017", "pc", &format!("{}g", &key[..63])).is_err());
    }

    /// A reader that counts what it hands out
    struct Counting<'a> {
        data: &'a [u8],
        given: usize,
    }

    impl std::io::Read for Counting<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = buf.len().min(self.data.len() - self.given);
            buf[..n].copy_from_slice(&self.data[self.given..self.given + n]);
            self.given += n;
            Ok(n)
        }
    }

    fn id_of(data: &[u8]) -> (Option<String>, usize) {
        let mut reader = Counting { data, given: 0 };
        let id = agent_id_from(&mut reader);
        (id, reader.given)
    }

    #[test]
    fn the_report_reads_only_the_agent_id_of_client_keys() {
        let key = "f".repeat(64);
        let line = format!("017 pc-01-123456789 any {key}\n");
        let (id, given) = id_of(line.as_bytes());
        assert_eq!(id.as_deref(), Some("017"));
        assert!(
            given <= KEYS_PREFIX,
            "{given} bytes of client.keys were read"
        );
        let (id, given) = id_of(format!("123456789 x any {key}").as_bytes());
        assert_eq!(id.as_deref(), Some("123456789"));
        assert_eq!(given, KEYS_PREFIX);
        assert_eq!(id_of(b"1234567890 x").0, None);
        assert_eq!(id_of(b"").0, None);
        assert_eq!(id_of(b"abc x any k").0, None);
        assert_eq!(id_of(b"01 x any k").0, None);
    }

    #[test]
    fn state_files_of_both_versions_parse() {
        let linux_414 = include_str!("testdata/linux-4.14.11/wazuh-agentd.state");
        let linux_410 = include_str!("testdata/linux-4.10.5/wazuh-agentd.state");
        let s = parse_state(linux_414);
        assert_eq!(s.status, "connected");
        assert_eq!(
            s.last_keepalive, "",
            "4.14.11 leaves it empty while connected"
        );
        assert_eq!(s.last_ack, "2026-12-06 20:30:44");
        let s = parse_state(linux_410);
        assert_eq!(s.status, "connected");
        assert_eq!(s.last_keepalive, "2026-12-06 20:31:28");
        assert_eq!(
            parse_state("status='hacked'\nlast_ack='now; rm'\n"),
            State::default()
        );
    }

    #[test]
    fn versions_of_every_source() {
        assert_eq!(
            version_of_json(include_str!("testdata/linux-4.14.11/VERSION.json")),
            Some(Version(4, 14, 11))
        );
        assert_eq!(
            version_of_json(include_str!("testdata/windows-4.14.11/VERSION.json")),
            Some(Version(4, 14, 11))
        );
        assert_eq!(
            version_of_control(include_str!("testdata/linux-4.10.5/wazuh-control.head")),
            Some(Version(4, 10, 5))
        );
        assert_eq!(
            version_of_file(include_str!("testdata/windows-4.10.5/VERSION")),
            Some(Version(4, 10, 5))
        );
        assert_eq!(parse_version("Wazuh v4.14.11"), Some(Version(4, 14, 11)));
        assert_eq!(parse_version("4.14"), None);
        assert_eq!(parse_version("4.14.11.1"), None);
        assert_eq!(parse_version("4.x.1"), None);
        assert!(Version(4, 10, 5) < Version(4, 14, 11));
        assert!(Version(4, 9, 99) < Version(4, 10, 0));
    }
}
