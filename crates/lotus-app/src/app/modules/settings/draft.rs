use std::hash::{DefaultHasher, Hash, Hasher};

use lotus_core::settings::{DockSettings, InterfaceFont};
use lotus_settings_protocol::{
    MascotSelection, Reply, SettingsChange, SettingsSnapshot, SupportOutcome,
};

use super::window::{SettingsReplies, SettingsWindow};
use crate::app::dock::DockRuntime;
use crate::app::settings_persistence::{
    PersistenceRequestError, SettingsPersistence, SettingsSaveReason,
};

pub(in crate::app) fn settings_snapshot(settings: &DockSettings) -> SettingsSnapshot {
    SettingsSnapshot {
        general: settings.general_options(),
        mascot: settings
            .mascot_image_path
            .as_deref()
            .map_or(MascotSelection::Default, mascot_selection),
        appearance: settings.into(),
        taskbar: settings.taskbar_options(),
        status: settings.status_options(),
        search: settings.search_options(),
    }
}

pub(super) fn mascot_selection(path: &str) -> MascotSelection {
    let mut identity = DefaultHasher::new();
    path.hash(&mut identity);
    MascotSelection::Custom(identity.finish())
}

fn merge_snapshot(
    settings: &DockSettings,
    baseline: &SettingsSnapshot,
    next: &SettingsSnapshot,
    imported_mascot: Option<&str>,
) -> Option<DockSettings> {
    let mut candidate = settings.clone();
    candidate.set_general_options(next.general);
    candidate.set_taskbar_options(next.taskbar);
    candidate.set_status_options(next.status);
    candidate.set_search_options(next.search);
    if next.mascot != baseline.mascot {
        candidate.mascot_image_path = match next.mascot {
            MascotSelection::Default => None,
            selection @ MascotSelection::Custom(_) => {
                let path =
                    imported_mascot.filter(|path| mascot_selection(path) == selection)?;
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
    Some(candidate)
}

impl SettingsWindow {
    /// A queued save replies when the worker completes. All other requests reply here.
    pub(super) fn apply(
        &mut self,
        generation: u64,
        change: &SettingsChange,
        replies: &SettingsReplies,
        dock: &DockRuntime,
        persistence: &SettingsPersistence,
        mode: lotus_windows::startup::StartupMode,
    ) -> Option<Reply> {
        if persistence.restart_required() {
            return Some(Reply::Support(SupportOutcome::RestartRequired));
        }
        if persistence.has_pending_operation() {
            return Some(Reply::Busy);
        }
        let settings = dock.settings();
        let current = settings_snapshot(settings);
        if current != change.baseline {
            return Some(Reply::Conflict(current));
        }

        let mut candidate = if current == change.next {
            settings.clone()
        } else if let Some(candidate) = merge_snapshot(
            settings,
            &change.baseline,
            &change.next,
            self.imported_mascot(),
        ) {
            candidate
        } else {
            return Some(Reply::MascotExpired);
        };
        self.merge_app_icons(&mut candidate);
        if mode == lotus_windows::startup::StartupMode::StandaloneShell {
            crate::app::startup::enforce_shell_search(&mut candidate);
        }
        let candidate = match dock.prepare_settings(candidate) {
            Ok(Some(candidate)) => candidate,
            Ok(None) => {
                self.app_icons_saved(generation, settings);
                return Some(Reply::Applied(current));
            }
            Err(error) => {
                lotus_windows::diagnostics::record_error("settings.prepare_failed", &error);
                return Some(Reply::SaveFailed);
            }
        };
        let reason = SettingsSaveReason::Apply {
            generation,
            replies: replies.clone(),
        };
        match persistence.request_save(reason, candidate) {
            Ok(()) => None,
            Err(PersistenceRequestError::Busy) => Some(Reply::Busy),
            Err(PersistenceRequestError::Unavailable) => Some(Reply::SaveFailed),
            Err(PersistenceRequestError::RestartRequired) => {
                Some(Reply::Support(SupportOutcome::RestartRequired))
            }
        }
    }
}
