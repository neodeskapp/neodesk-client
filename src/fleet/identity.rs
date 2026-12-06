#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FleetIdentity {
    pub companion: bool,
    pub admin: bool,
}

pub(super) fn fields(installed_companion: bool, elevated: bool, system: &str) -> FleetIdentity {
    FleetIdentity {
        companion: installed_companion,
        admin: can_run_admin(elevated, system),
    }
}

pub(super) fn can_run_admin(elevated: bool, system: &str) -> bool {
    system != "macos" && elevated
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_identity(system: &str, admin_when_elevated: bool) {
        for (product, installed_companion, companion) in [
            ("managed Companion", true, true),
            ("generic incoming-only build", false, false),
            ("Desktop", false, false),
        ] {
            for elevated in [false, true] {
                assert_eq!(
                    fields(installed_companion, elevated, system),
                    FleetIdentity {
                        companion,
                        admin: elevated && admin_when_elevated,
                    },
                    "{system}: {product}, elevated={elevated}",
                );
            }
        }
    }

    #[test]
    fn windows_reports_its_elevation() {
        check_identity("windows", true);
    }

    #[test]
    fn linux_reports_its_elevation() {
        check_identity("linux", true);
    }

    #[test]
    fn macos_reports_no_administrator_execution() {
        check_identity("macos", false);
    }
}
