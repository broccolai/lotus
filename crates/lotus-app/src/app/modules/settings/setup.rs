use lotus_core::settings::{CURRENT_ONBOARDING_VERSION, SetupOptions};
use lotus_settings_protocol::{Reply, SetupAction, SetupOutcome};

use super::{SettingsEvent, SettingsReplies, SettingsWindow};
use crate::app::DockRuntime;
use crate::app::settings_persistence::{
    PersistenceRequestError, SettingsPersistence, SettingsSaveReason,
};

impl SettingsWindow {
    pub(super) fn handle_setup(
        &mut self,
        action: SetupAction,
        replies: &SettingsReplies,
        dock: &DockRuntime,
        persistence: &SettingsPersistence,
    ) -> SettingsEvent {
        let outcome = if self.first_run() {
            let reason = SettingsSaveReason::Setup {
                replies: replies.clone(),
            };
            match submit_setup(dock, persistence, action.baseline, action.next, reason) {
                Submission::Queued => return SettingsEvent::Handled,
                Submission::Unchanged => SetupOutcome::Saved,
                Submission::Rejected(outcome) => outcome,
            }
        } else {
            SetupOutcome::Failed
        };
        let _ = replies.try_send(Reply::Setup(outcome));
        SettingsEvent::Handled
    }
}

enum Submission {
    Queued,
    Unchanged,
    Rejected(SetupOutcome),
}

fn submit_setup(
    dock: &DockRuntime,
    persistence: &SettingsPersistence,
    baseline: SetupOptions,
    next: SetupOptions,
    reason: SettingsSaveReason,
) -> Submission {
    let current = dock.settings().setup_options();
    if current != baseline {
        return Submission::Rejected(SetupOutcome::Conflict(current));
    }
    if persistence.has_pending_operation() {
        return Submission::Rejected(SetupOutcome::Busy);
    }

    let mut candidate = dock.settings().clone();
    candidate.set_setup_options(next);
    candidate.onboarding_version =
        candidate.onboarding_version.max(CURRENT_ONBOARDING_VERSION);
    let candidate = match dock.prepare_settings(candidate) {
        Ok(Some(candidate)) => candidate,
        Ok(None) => return Submission::Unchanged,
        Err(error) => {
            lotus_windows::diagnostics::record_error("settings.setup_prepare", &error);
            return Submission::Rejected(SetupOutcome::Failed);
        }
    };
    match persistence.request_save(reason, candidate) {
        Ok(()) => Submission::Queued,
        Err(PersistenceRequestError::Busy) => Submission::Rejected(SetupOutcome::Busy),
        Err(
            PersistenceRequestError::Unavailable | PersistenceRequestError::RestartRequired,
        ) => Submission::Rejected(SetupOutcome::Failed),
    }
}
