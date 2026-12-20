use lotus_core::session::SessionProfile;
use lotus_core::settings::{DockSettings, PreparedSettings};
use lotus_settings_protocol::{DraftError, Reply, SettingsChange, SupportOutcome};

use super::window::{SettingsReplies, SettingsWindow};
use crate::error::AppError;
use crate::settings::persistence::{
    PersistenceRequestError, SettingsPersistence, SettingsSaveReason,
};

pub(super) fn prepare_settings(
    applied: &DockSettings,
    candidate: DockSettings,
) -> Result<Option<PreparedSettings>, AppError> {
    let next = PreparedSettings::new(candidate);
    crate::features::dock::metrics(next.settings())?;
    Ok((next.settings() != applied).then_some(next))
}

impl SettingsWindow {
    /// A queued save replies when the worker completes. All other requests reply here.
    pub(super) fn apply(
        &mut self,
        generation: u64,
        change: &SettingsChange,
        replies: &SettingsReplies,
        settings: &DockSettings,
        persistence: &SettingsPersistence,
        profile: SessionProfile,
    ) -> Option<Reply> {
        if persistence.restart_required() {
            return Some(Reply::Support(SupportOutcome::RestartRequired));
        }
        if persistence.has_pending_operation() {
            return Some(Reply::Busy);
        }
        let mut candidate = match change.candidate(settings, self.imported_mascot()) {
            Ok(None) if !self.icons_dirty() => {
                return Some(Reply::Applied(change.baseline.clone()));
            }
            Ok(candidate) => candidate.unwrap_or_else(|| settings.clone()),
            Err(DraftError::Conflict) => return Some(Reply::Conflict(settings.into())),
            Err(DraftError::MascotExpired) => return Some(Reply::MascotExpired),
        };
        self.merge_app_icons(&mut candidate);
        profile.enforce_preferences(&mut candidate);
        let candidate = match prepare_settings(settings, candidate) {
            Ok(Some(candidate)) => candidate,
            Ok(None) => {
                self.app_icons_saved(generation, settings);
                return Some(Reply::Applied(change.baseline.clone()));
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
