use std::hash::{DefaultHasher, Hash, Hasher};

use lotus_core::settings::{CURRENT_ONBOARDING_VERSION, DockSettings, InterfaceFont};

use super::{MascotSelection, SettingsChange, SettingsSnapshot, SetupAction, SetupOptions};

impl From<&DockSettings> for SettingsSnapshot {
    fn from(settings: &DockSettings) -> Self {
        Self {
            general: settings.general_options(),
            mascot: settings
                .mascot_image_path
                .as_deref()
                .map_or(MascotSelection::Default, MascotSelection::custom),
            appearance: settings.into(),
            taskbar: settings.taskbar_options(),
            status: settings.status_options(),
            search: settings.search_options(),
        }
    }
}

impl MascotSelection {
    pub fn custom(path: &str) -> Self {
        let mut identity = DefaultHasher::new();
        path.hash(&mut identity);
        Self::Custom(identity.finish())
    }
}

#[derive(Debug, PartialEq)]
pub enum DraftError {
    Conflict,
    MascotExpired,
}

impl SettingsChange {
    /// Only the fields exposed by Settings participate in conflict detection.
    /// Pins and other shell-owned state come from the latest applied preferences.
    pub fn candidate(
        &self,
        settings: &DockSettings,
        imported_mascot: Option<&str>,
    ) -> Result<Option<DockSettings>, DraftError> {
        if self.baseline != SettingsSnapshot::from(settings) {
            return Err(DraftError::Conflict);
        }
        if self.baseline == self.next {
            return Ok(None);
        }
        let baseline = &self.baseline;
        let next = &self.next;
        let mut candidate = settings.clone();
        candidate.set_general_options(next.general);
        candidate.set_taskbar_options(next.taskbar);
        candidate.set_status_options(next.status);
        candidate.set_search_options(next.search);
        if next.mascot != baseline.mascot {
            candidate.mascot_image_path = match next.mascot {
                MascotSelection::Default => None,
                selection @ MascotSelection::Custom(_) => {
                    let path = imported_mascot
                        .filter(|path| MascotSelection::custom(path) == selection)
                        .ok_or(DraftError::MascotExpired)?;
                    Some(path.to_owned())
                }
            };
        }
        let appearance = &next.appearance;
        let baseline = &baseline.appearance;
        if appearance.background != baseline.background {
            candidate.background_color = appearance.background.hex();
        }
        if appearance.accent != baseline.accent {
            candidate.accent_color = appearance.accent.hex();
        }
        if appearance.foreground != baseline.foreground {
            candidate.foreground_color = appearance.foreground.hex();
        }
        candidate.use_acrylic = appearance.acrylic;
        candidate.background_opacity = appearance.opacity;
        candidate.corner_radius = appearance.corner_radius;
        if appearance.font != baseline.font {
            candidate.interface_font = InterfaceFont::system(&appearance.font);
        }
        Ok(Some(candidate))
    }
}

impl SetupAction {
    pub fn candidate(
        self,
        settings: &DockSettings,
    ) -> Result<Option<DockSettings>, SetupOptions> {
        let current = settings.setup_options();
        if self.baseline != current {
            return Err(current);
        }
        if self.next == current && settings.onboarding_version >= CURRENT_ONBOARDING_VERSION
        {
            return Ok(None);
        }
        let mut candidate = settings.clone();
        candidate.set_setup_options(self.next);
        candidate.onboarding_version =
            candidate.onboarding_version.max(CURRENT_ONBOARDING_VERSION);
        Ok(Some(candidate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UpdateChannel;

    #[test]
    fn setup_records_completion_once_and_rejects_a_stale_layout() {
        let current = DockSettings::default();
        let options = current.setup_options();
        let action = SetupAction {
            baseline: options,
            next: options,
        };
        let mut saved = action.candidate(&current).unwrap().unwrap();
        assert_eq!(saved.onboarding_version, CURRENT_ONBOARDING_VERSION);
        assert_eq!(action.candidate(&saved), Ok(None));
        saved.auto_hide_dock = !saved.auto_hide_dock;
        assert_eq!(action.candidate(&saved), Err(saved.setup_options()));
    }

    fn draft(settings: &DockSettings) -> SettingsChange {
        let baseline = SettingsSnapshot::from(settings);
        SettingsChange {
            next: baseline.clone(),
            baseline,
        }
    }

    #[test]
    fn unchanged_draft_still_checks_its_baseline() {
        let mut current = DockSettings::default();
        let change = draft(&current);
        assert_eq!(change.candidate(&current, None), Ok(None));
        current.icon_size += 1;
        assert_eq!(change.candidate(&current, None), Err(DraftError::Conflict));
    }

    #[test]
    fn conflict_rebase_keeps_edits_and_latest_shell_owned_state() {
        let mut current = DockSettings {
            background_color: "#abcdef".into(),
            ..DockSettings::default()
        };
        let mut change = draft(&current);
        change.next.general.update_channel = UpdateChannel::Alpha;
        current.icon_size += 1;
        current.item_order.push("new pin".into());
        assert_eq!(change.candidate(&current, None), Err(DraftError::Conflict));
        let latest = SettingsSnapshot::from(&current);
        change.next = change.next.rebase(&change.baseline, latest.clone());
        change.baseline = latest;
        let candidate = change.candidate(&current, None).unwrap().unwrap();
        current.update_channel = UpdateChannel::Alpha;
        assert_eq!(candidate, current);
    }

    #[test]
    fn only_the_selected_import_can_replace_a_mascot() {
        let current = DockSettings::default();
        let mut change = draft(&current);
        change.next.mascot = MascotSelection::custom("chosen");
        assert_eq!(
            change.candidate(&current, Some("other")),
            Err(DraftError::MascotExpired)
        );
        let candidate = change.candidate(&current, Some("chosen")).unwrap().unwrap();
        assert_eq!(candidate.mascot_image_path.as_deref(), Some("chosen"));
    }
}
