//! The answer of `GET {api}/api/branding` and what the client does with it.
//!
//! The server sends its branding mode (`neodesk` or `custom`) and
//! `powered_by`, its decision that the "Powered by NeoDesk" badge must be
//! shown. A server from before these fields sends neither. The windows
//! decide on the badge from what is stored here (branding_model.dart,
//! `poweredByBadgeShown`).
//!
//! The file needs only serde, so its tests run in a scratch crate with
//! serde (derive) and serde_json that includes it with `#[path]`.

use serde::Deserialize;

pub const MODE_NEODESK: &str = "neodesk";
pub const MODE_CUSTOM: &str = "custom";

/// Values of the `branding-powered-by` option. Empty means the client has
/// not read an answer since it learned about the field.
pub const POWERED_BY_SHOW: &str = "Y";
pub const POWERED_BY_HIDE: &str = "N";
/// The server did not send `powered_by` (a server from before the field).
pub const POWERED_BY_UNSENT: &str = "-";

#[derive(Debug, Default, Deserialize)]
pub struct BrandingLogoPayload {
    #[serde(default)]
    pub mime: String,
    #[serde(default)]
    pub data_base64: String,
    #[serde(default)]
    pub url: String,
}

/// The hoster's square icon. The server sends PNG only; the client checks
/// it before use (branding_icon.rs).
#[derive(Debug, Default, Deserialize)]
pub struct BrandingIconPayload {
    #[serde(default)]
    pub mime: String,
    #[serde(default)]
    pub data_base64: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct BrandingPayload {
    #[serde(default)]
    pub revision: String,
    #[serde(default)]
    pub company_name: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub website: String,
    #[serde(default)]
    pub accent_color: String,
    #[serde(default)]
    pub background_color: String,
    #[serde(default)]
    pub support_contact: String,
    #[serde(default)]
    pub logo: Option<BrandingLogoPayload>,
    /// Left out when the hoster has none, in NeoDesk mode and by servers
    /// from before the field.
    #[serde(default)]
    pub icon: Option<BrandingIconPayload>,
    /// `neodesk` or `custom`; empty from a server without modes.
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub powered_by: Option<bool>,
}

/// What a branding answer does to the branding the client shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrandingStep {
    /// NeoDesk branding: drop what the server applied before.
    Clear,
    /// Take the answer's name, contact, colours and logo.
    Apply,
}

impl BrandingPayload {
    /// The server's mode, or "" when it sent none (or one this client does
    /// not know).
    pub fn mode(&self) -> &'static str {
        match self.mode.trim().to_ascii_lowercase().as_str() {
            MODE_NEODESK => MODE_NEODESK,
            MODE_CUSTOM => MODE_CUSTOM,
            _ => "",
        }
    }

    fn is_empty_profile(&self) -> bool {
        self.company_name.trim().is_empty()
            && self.phone.trim().is_empty()
            && self.email.trim().is_empty()
            && self.website.trim().is_empty()
            && self.accent_color.trim().is_empty()
            && self.background_color.trim().is_empty()
            && self
                .logo
                .as_ref()
                .map(|l| l.data_base64.is_empty() && l.url.is_empty())
                .unwrap_or(true)
    }

    /// The mode decides when the server sends one. Without it, revision "0"
    /// (Client Branding never saved) and an answer without any field are
    /// NeoDesk branding, as before the mode existed.
    pub fn step(&self) -> BrandingStep {
        match self.mode() {
            MODE_NEODESK => BrandingStep::Clear,
            MODE_CUSTOM => BrandingStep::Apply,
            _ => {
                let revision = self.revision.trim();
                if revision.is_empty() || revision == "0" || self.is_empty_profile() {
                    BrandingStep::Clear
                } else {
                    BrandingStep::Apply
                }
            }
        }
    }

    /// The revision to remember after the answer.
    pub fn stored_revision(&self) -> String {
        let revision = self.revision.trim();
        if revision.is_empty() {
            "0".to_owned()
        } else {
            revision.to_owned()
        }
    }

    /// The value of the `branding-powered-by` option for this answer.
    pub fn powered_by_option(&self) -> &'static str {
        match self.powered_by {
            Some(true) => POWERED_BY_SHOW,
            Some(false) => POWERED_BY_HIDE,
            None => POWERED_BY_UNSENT,
        }
    }
}

/// Branding applied by a client from before `mode` and `powered_by` has no
/// `branding-powered-by` yet. Such a client asks for the whole answer once
/// (no If-None-Match, no skip on an unchanged revision), so the two fields
/// arrive without waiting for the hoster's next change.
pub fn needs_full_answer(server_managed: bool, stored_powered_by: &str) -> bool {
    server_managed && stored_powered_by.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> BrandingPayload {
        serde_json::from_str(json).unwrap()
    }

    const CUSTOM: &str = r##"{
        "schema_version": 1, "revision": "1764400000000",
        "company_name": "Fernhill IT", "phone": "+49 30 5550 1420",
        "accent_color": "#3aa35c", "support_contact": "",
        "profiles": {"neodesk": {"apply": ["company_name", "powered_by"]}},
        "sync_modes": []
    }"##;

    fn with(json: &str, fields: &str) -> String {
        let end = json.rfind('}').unwrap();
        format!("{}, {}}}", &json[..end], fields)
    }

    #[test]
    fn custom_branding_with_the_badge_field() {
        let p = parse(&with(CUSTOM, r#""mode": "custom", "powered_by": true"#));
        assert_eq!(p.mode(), MODE_CUSTOM);
        assert_eq!(p.step(), BrandingStep::Apply);
        assert_eq!(p.powered_by_option(), POWERED_BY_SHOW);
        assert_eq!(p.company_name, "Fernhill IT");
    }

    #[test]
    fn custom_branding_whose_badge_the_server_turned_off() {
        let p = parse(&with(CUSTOM, r#""mode": "custom", "powered_by": false"#));
        assert_eq!(p.step(), BrandingStep::Apply);
        assert_eq!(p.powered_by_option(), POWERED_BY_HIDE);
    }

    #[test]
    fn an_older_server_sends_neither_field() {
        let p = parse(CUSTOM);
        assert_eq!(p.mode(), "");
        assert_eq!(p.step(), BrandingStep::Apply);
        assert_eq!(p.powered_by_option(), POWERED_BY_UNSENT);
        assert_eq!(p.stored_revision(), "1764400000000");
    }

    #[test]
    fn a_null_badge_field_counts_as_unsent() {
        let p = parse(&with(CUSTOM, r#""mode": "custom", "powered_by": null"#));
        assert_eq!(p.powered_by_option(), POWERED_BY_UNSENT);
    }

    #[test]
    fn neodesk_mode_clears_the_branding_whatever_else_it_says() {
        // The NeoDesk defaults the server sends in NeoDesk mode
        let p = parse(
            r##"{"revision": "0", "company_name": "NeoDesk", "accent_color": "#4f6ef7",
                "mode": "neodesk", "powered_by": false}"##,
        );
        assert_eq!(p.step(), BrandingStep::Clear);
        assert_eq!(p.stored_revision(), "0");
        // A saved revision and a name do not turn NeoDesk mode into custom
        let p = parse(&with(CUSTOM, r#""mode": "NeoDesk", "powered_by": true"#));
        assert_eq!(p.mode(), MODE_NEODESK);
        assert_eq!(p.step(), BrandingStep::Clear);
    }

    #[test]
    fn custom_mode_applies_before_client_branding_was_saved() {
        let p = parse(
            r##"{"revision": "0", "company_name": "NeoDesk", "accent_color": "#4f6ef7",
                "mode": "custom", "powered_by": true}"##,
        );
        assert_eq!(p.step(), BrandingStep::Apply);
    }

    #[test]
    fn without_a_mode_revision_zero_and_empty_answers_clear() {
        let p = parse(r##"{"revision": "0", "company_name": "NeoDesk", "accent_color": "#4f6ef7"}"##);
        assert_eq!(p.step(), BrandingStep::Clear);
        let p = parse(r#"{"revision": "17"}"#);
        assert_eq!(p.step(), BrandingStep::Clear);
        assert_eq!(p.stored_revision(), "17");
        let p = parse(r#"{"revision": ""}"#);
        assert_eq!(p.stored_revision(), "0");
        // A mode this client doesn't know is no mode
        let p = parse(r#"{"revision": "0", "company_name": "Fernhill IT", "mode": "partner"}"#);
        assert_eq!(p.mode(), "");
        assert_eq!(p.step(), BrandingStep::Clear);
    }

    #[test]
    fn the_icon_is_read_next_to_the_logo() {
        let p = parse(&with(
            CUSTOM,
            r#""mode": "custom", "powered_by": true,
               "logo": {"mime": "image/png", "data_base64": "bG9nbw=="},
               "icon": {"mime": "image/png", "data_base64": "aWNvbg=="}"#,
        ));
        assert_eq!(p.step(), BrandingStep::Apply);
        let icon = p.icon.as_ref().expect("icon");
        assert_eq!(icon.mime, "image/png");
        assert_eq!(icon.data_base64, "aWNvbg==");
        assert_eq!(p.logo.as_ref().expect("logo").data_base64, "bG9nbw==");
    }

    #[test]
    fn an_answer_without_an_icon_has_none() {
        assert!(parse(CUSTOM).icon.is_none());
        let p = parse(&with(CUSTOM, r#""mode": "custom", "icon": null"#));
        assert!(p.icon.is_none());
    }

    #[test]
    fn branding_from_before_the_fields_is_read_again_in_full() {
        assert!(needs_full_answer(true, ""));
        assert!(!needs_full_answer(true, POWERED_BY_UNSENT));
        assert!(!needs_full_answer(true, POWERED_BY_SHOW));
        assert!(!needs_full_answer(false, ""));
    }
}
