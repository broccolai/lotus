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
        let preview = SessionProfile::Preview.settings_directory(live);
        let rehearsal = SessionProfile::Rehearsal.settings_directory(live);
        assert_ne!(preview, rehearsal);
        assert_ne!(preview, live);
        assert_ne!(rehearsal, live);
        assert_eq!(SessionProfile::SignIn.settings_directory(live), live);
    }

    #[test]
    fn hiding_the_dock_keeps_shell_shortcuts_without_overriding_preview() {
        use SessionProfile::{Preview, Rehearsal, SignIn};

        for (profile, shell) in [(Preview, false), (Rehearsal, true), (SignIn, true)] {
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
            assert!(modules.alt_tab);
            assert_eq!(modules.search, shell);
            assert_eq!(settings.search_open_with_windows_key, shell);
        }
    }
}
