use std::path::{Path, PathBuf};

use crate::settings::DockSettings;

/// Chosen at startup. Losing a supervisor must never switch the active profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionProfile {
    Preview,
    Rehearsal,
    SignIn,
}

impl SessionProfile {
    pub const fn integrates_shell(self) -> bool {
        !matches!(self, Self::Preview)
    }

    pub fn settings_directory(self, live: &Path) -> PathBuf {
        match self {
            Self::Preview => live.join("preview"),
            Self::Rehearsal => live.join("rehearsal"),
            Self::SignIn => live.to_owned(),
        }
    }

    /// Search is the shell's way into Windows, even with the app dock hidden.
    pub fn enforce_preferences(self, settings: &mut DockSettings) {
        if self.integrates_shell() {
            settings.search_enabled = true;
            settings.search_open_with_windows_key = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ModuleSet;

    #[test]
    fn only_sign_in_uses_the_live_profile() {
        let live = Path::new("profile");
        assert_eq!(
            SessionProfile::Preview.settings_directory(live),
            live.join("preview")
        );
        assert_eq!(
            SessionProfile::Rehearsal.settings_directory(live),
            live.join("rehearsal")
        );
        assert_eq!(SessionProfile::SignIn.settings_directory(live), live);
    }

    #[test]
    fn hiding_the_dock_keeps_shell_shortcuts_available() {
        for profile in [SessionProfile::Rehearsal, SessionProfile::SignIn] {
            let mut settings = DockSettings {
                show_app_dock: false,
                search_enabled: false,
                search_open_with_windows_key: false,
                alt_tab_enabled: true,
                ..DockSettings::default()
            };
            profile.enforce_preferences(&mut settings);
            let modules = ModuleSet::from_settings(&settings);
            assert!(!settings.show_app_dock);
            assert!(modules.search);
            assert!(modules.alt_tab);
            assert!(settings.search_open_with_windows_key);
        }
    }

    #[test]
    fn preview_leaves_preferences_alone() {
        let mut settings = DockSettings {
            search_enabled: false,
            search_open_with_windows_key: false,
            ..DockSettings::default()
        };
        let original = settings.clone();
        SessionProfile::Preview.enforce_preferences(&mut settings);
        assert_eq!(settings, original);
        assert!(!SessionProfile::Preview.integrates_shell());
    }
}
