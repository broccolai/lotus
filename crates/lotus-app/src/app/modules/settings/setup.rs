use lotus_core::settings::DockSettings;
use lotus_settings_protocol::{Reply, SetupAction, SetupOutcome};

use super::draft::prepare_settings;
use super::{SettingsEvent, SettingsReplies, SettingsWindow};
use crate::app::settings_persistence::{
    PersistenceRequestError, SettingsPersistence, SettingsSaveReason,
};

impl SettingsWindow {
    pub(super) fn handle_setup(
        &mut self,
        action: SetupAction,
        replies: &SettingsReplies,
        settings: &DockSettings,
        persistence: &SettingsPersistence,
    ) -> SettingsEvent {
        let outcome = if self.first_run() {
            submit_setup(settings, persistence, action, replies)
        } else {
            Some(SetupOutcome::Failed)
        };
        if let Some(outcome) = outcome {
            let _ = replies.try_send(Reply::Setup(outcome));
        }
        SettingsEvent::Handled
    }
}

// As with Apply, a queued write replies through its completion.
fn submit_setup(
    settings: &DockSettings,
    persistence: &SettingsPersistence,
    action: SetupAction,
    replies: &SettingsReplies,
) -> Option<SetupOutcome> {
    let candidate = match action.candidate(settings) {
        Err(current) => return Some(SetupOutcome::Conflict(current)),
        Ok(_) if persistence.has_pending_operation() => return Some(SetupOutcome::Busy),
        Ok(None) => return Some(SetupOutcome::Saved),
        Ok(Some(candidate)) => candidate,
    };
    let candidate = match prepare_settings(settings, candidate) {
        Ok(Some(candidate)) => candidate,
        Ok(None) => return Some(SetupOutcome::Saved),
        Err(error) => {
            lotus_windows::diagnostics::record_error("settings.setup_prepare", &error);
            return Some(SetupOutcome::Failed);
        }
    };
    let reason = SettingsSaveReason::Setup {
        replies: replies.clone(),
    };
    match persistence.request_save(reason, candidate) {
        Ok(()) => None,
        Err(PersistenceRequestError::Busy) => Some(SetupOutcome::Busy),
        Err(
            PersistenceRequestError::Unavailable | PersistenceRequestError::RestartRequired,
        ) => Some(SetupOutcome::Failed),
    }
}
