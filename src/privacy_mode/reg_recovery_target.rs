//! Which registry value Windows privacy mode may restore.
//!
//! Privacy mode records the display connectivity value it changed
//! (`...\GraphicsDrivers\Connectivity\<monitor set>\Recent`) and the service
//! writes it back beneath HKLM. The record sits in the options, so the
//! service checks the target before it opens anything: only the `Recent`
//! value of one direct subkey of `Connectivity`.
//!
//! Std only, so the tests run alone:
//! `rustc --edition 2021 --test src/privacy_mode/reg_recovery_target.rs`.

/// The display settings of Windows, beneath HKLM.
pub(crate) const REG_GRAPHICS_DRIVERS_PATH: &str =
    "SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers";
/// Their monitor sets, beneath [`REG_GRAPHICS_DRIVERS_PATH`].
pub(crate) const REG_CONNECTIVITY_PATH: &str = "Connectivity";
/// The value privacy mode changes in a monitor set.
pub(crate) const RECENT: &str = "Recent";

/// The monitor set a recovery record names, or why the record is refused.
pub(crate) fn connectivity_subkey<'a>(path: &'a str, key: &str) -> Result<&'a str, &'static str> {
    const REFUSED: &str = "Invalid display connectivity recovery target";
    let prefix = format!("{REG_GRAPHICS_DRIVERS_PATH}\\{REG_CONNECTIVITY_PATH}\\");
    // Registry names don't depend on case
    let subkey = path
        .get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(&prefix))
        .map(|_| &path[prefix.len()..])
        .ok_or(REFUSED)?;
    if key != RECENT
        || subkey.is_empty()
        || matches!(subkey, "." | "..")
        || subkey.chars().any(|c| matches!(c, '\\' | '/' | '\0'))
    {
        return Err(REFUSED);
    }
    Ok(subkey)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(subkey: &str) -> String {
        format!("{REG_GRAPHICS_DRIVERS_PATH}\\{REG_CONNECTIVITY_PATH}\\{subkey}")
    }

    #[test]
    fn a_monitor_set_s_recent_value_is_restored() {
        let path = target("MSI0001_00_07E8_D4^9C3B");
        assert_eq!(connectivity_subkey(&path, RECENT), Ok("MSI0001_00_07E8_D4^9C3B"));
        let lower = path.to_ascii_lowercase();
        assert_eq!(connectivity_subkey(&lower, RECENT), Ok("msi0001_00_07e8_d4^9c3b"));
    }

    #[test]
    fn other_keys_and_values_are_refused() {
        for path in [
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run".to_owned(),
            "SYSTEM\\CurrentControlSet\\Services\\NeoDesk".to_owned(),
            format!("{REG_GRAPHICS_DRIVERS_PATH}\\{REG_CONNECTIVITY_PATH}"),
            format!("{REG_GRAPHICS_DRIVERS_PATH}\\Configuration\\x"),
            target(""),
            target("."),
            target(".."),
            target("a\\b"),
            target("..\\..\\..\\Services\\NeoDesk"),
            target("a/b"),
            target("a\0b"),
            "SYSTEM".to_owned(),
            String::new(),
        ] {
            assert!(connectivity_subkey(&path, RECENT).is_err(), "{path:?}");
        }
        assert!(connectivity_subkey(&target("set"), "ImagePath").is_err());
        assert!(connectivity_subkey(&target("set"), "").is_err());
    }

    #[test]
    fn a_path_with_multibyte_text_does_not_panic() {
        let path = "SYSTEM\\CurrentControlSet\\Control\\Graphicsé";
        assert!(connectivity_subkey(path, RECENT).is_err());
    }
}
