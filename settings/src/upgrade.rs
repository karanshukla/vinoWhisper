//! How this install takes a release: the same kind over itself, never another.

use std::path::Path;

use crate::sandbox;

/// A command that installs the release named by `VINO_UPDATE_TAG`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upgrade {
    pub command: Vec<String>,
    /// A system-wide Flatpak: the host may ask for an administrator's password.
    pub asks_for_password: bool,
}

/// `None` where there is nothing to run: a source build, a PyPI install, a Flatpak built here.
pub fn upgrade() -> Option<Upgrade> {
    if sandbox::flatpak_id().is_some() {
        let app_path = sandbox::info_value("Instance", "app-path");
        return sandbox::is_release()
            .then(|| flatpak(app_path.as_deref().unwrap_or_default(), &crate::home()));
    }
    let script = crate::home().join(".local/bin/vinowhisper-upgrade");
    (crate::version::VERSION != "dev" && script.is_file()).then(|| Upgrade {
        command: vec![script.to_string_lossy().into_owned()],
        asks_for_password: false,
    })
}

// In a sandbox of its own: the update ends by restarting the tray, and one started from the
// tray's sandbox would be killed with it. flatpak-spawn passes no environment on, so the tag
// goes as an argument.
const FLATPAK_UPDATE: &str =
    r#"exec flatpak-spawn --latest-version vinowhisper-flatpak-update "$VINO_UPDATE_TAG""#;

fn flatpak(app_path: &str, home: &Path) -> Upgrade {
    Upgrade {
        command: ["sh", "-c", FLATPAK_UPDATE].map(str::to_owned).to_vec(),
        asks_for_password: !Path::new(app_path).starts_with(home),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flatpak_updates_from_outside_the_trays_sandbox() {
        let home = Path::new("/home/k");
        let user = flatpak("/home/k/.local/share/flatpak/app/x/files", home);
        assert!(user.command[2].contains("flatpak-spawn --latest-version"));
        assert!(
            user.command[2].ends_with(r#""$VINO_UPDATE_TAG""#),
            "{:?}",
            user.command
        );
        assert!(!user.asks_for_password);
    }

    #[test]
    fn a_system_flatpak_or_an_unknown_one_may_ask_for_a_password() {
        for path in ["/var/lib/flatpak/app/x/files", ""] {
            assert!(
                flatpak(path, Path::new("/home/k")).asks_for_password,
                "{path}"
            );
        }
    }

    #[test]
    fn a_source_build_has_no_upgrade_even_with_a_releases_script_left_behind() {
        assert_eq!(crate::version::VERSION, "dev", "tests are never stamped");
        assert_eq!(upgrade(), None);
    }
}
