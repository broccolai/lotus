use lotus_core::settings::{CURRENT_ONBOARDING_VERSION, DockSettings, SetupOptions};
use lotus_settings_protocol::{Reply, SetupAction, SetupMode, SetupOutcome};

use super::{
    SettingsEvent, SettingsReplies, SettingsWindow, SetupStage, settings_snapshot,
};
use crate::app::DockRuntime;
use crate::app::settings_persistence::{
    PersistenceRequestError, SettingsPersistence, SettingsSaveReason,
};

impl SettingsWindow {
    pub(super) fn handle_setup(
        &mut self,
        generation: u64,
        action: SetupAction,
        replies: SettingsReplies,
        dock: &DockRuntime,
        persistence: &SettingsPersistence,
    ) -> SettingsEvent {
        let outcome = match (self.setup_stage(), action) {
            (Some(SetupStage::Editing(mode)), SetupAction::Finish { baseline, next }) => {
                let reason = SettingsSaveReason::Setup {
                    generation,
                    mode,
                    replies: replies.clone(),
                };
                match submit_setup(dock, persistence, baseline, next, reason) {
                    Submission::Queued => return SettingsEvent::Handled,
                    Submission::Unchanged => {
                        return self.finish_setup(
                            generation,
                            mode,
                            replies,
                            dock.settings(),
                        );
                    }
                    Submission::Rejected(outcome) => outcome,
                }
            }
            (Some(SetupStage::Editing(SetupMode::Replay)), SetupAction::Cancel) => {
                self.set_setup_stage(generation, None);
                SetupOutcome::Canceled(settings_snapshot(dock.settings()))
            }
            (Some(SetupStage::AwaitingRestart), SetupAction::Restart) => {
                return SettingsEvent::RestartSetup(replies);
            }
            _ => SetupOutcome::Failed,
        };
        let _ = replies.try_send(Reply::Setup(outcome));
        SettingsEvent::Handled
    }

    pub(super) fn finish_setup(
        &mut self,
        generation: u64,
        mode: SetupMode,
        replies: SettingsReplies,
        settings: &DockSettings,
    ) -> SettingsEvent {
        match mode {
            SetupMode::Required => {
                self.set_setup_stage(generation, Some(SetupStage::AwaitingRestart));
                SettingsEvent::RestartSetup(replies)
            }
            SetupMode::Replay => {
                self.set_setup_stage(generation, None);
                let _ = replies.try_send(Reply::Setup(SetupOutcome::Saved(
                    settings_snapshot(settings),
                )));
                SettingsEvent::Handled
            }
        }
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
