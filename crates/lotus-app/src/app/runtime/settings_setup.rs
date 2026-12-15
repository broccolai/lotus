use lotus_core::settings::{CURRENT_ONBOARDING_VERSION, SetupOptions};
use lotus_settings_protocol::{Reply, SetupAction, SetupMode, SetupOutcome};
use lotus_windows::interaction::request_exit;

use super::settings_commit::restart_current_process;
use super::settings_events::SettingsEventContext;
use crate::app::AppError;
use crate::app::settings::{PreviewReplies, PreviewSetupStage, preview_settings};
use crate::app::settings_persistence::{PersistenceRequestError, SettingsSaveReason};

pub(super) fn run_setup(
    generation: u64,
    action: SetupAction,
    replies: &PreviewReplies,
    context: &mut SettingsEventContext<'_>,
) {
    let stage = context.auxiliary.preview_setup_stage();
    let outcome = match (stage, action) {
        (
            Some(PreviewSetupStage::Editing(mode)),
            SetupAction::Finish { baseline, next },
        ) => submit(generation, mode, baseline, next, replies, context),
        (Some(PreviewSetupStage::Editing(SetupMode::Replay)), SetupAction::Cancel) => {
            context.auxiliary.set_preview_setup_stage(generation, None);
            Some(SetupOutcome::Canceled(preview_settings(
                context.dock_model.settings(),
            )))
        }
        (Some(PreviewSetupStage::AwaitingRestart), SetupAction::Restart) => {
            Some(restart_initial_setup(context))
        }
        _ => Some(SetupOutcome::Failed),
    };
    if let Some(outcome) = outcome {
        let _ = replies.try_send(Reply::Setup(outcome));
    }
}

fn submit(
    generation: u64,
    mode: SetupMode,
    baseline: SetupOptions,
    next: SetupOptions,
    replies: &PreviewReplies,
    context: &mut SettingsEventContext<'_>,
) -> Option<SetupOutcome> {
    let settings = context.dock_model.settings();
    let current = settings.setup_options();
    if current != baseline {
        return Some(SetupOutcome::Conflict(current));
    }
    if context.settings_persistence.has_pending_operation() {
        return Some(SetupOutcome::Busy);
    }
    let mut candidate = settings.clone();
    candidate.set_setup_options(next);
    candidate.onboarding_version =
        candidate.onboarding_version.max(CURRENT_ONBOARDING_VERSION);
    match context.dock_model.prepare_settings(candidate) {
        Ok(Some(candidate)) => {
            let reason = SettingsSaveReason::PreviewSetup {
                generation,
                mode,
                replies: replies.clone(),
            };
            match context.settings_persistence.request_save(reason, candidate) {
                Ok(()) => None,
                Err(PersistenceRequestError::Busy) => Some(SetupOutcome::Busy),
                Err(
                    PersistenceRequestError::Unavailable
                    | PersistenceRequestError::RestartRequired,
                ) => Some(SetupOutcome::Failed),
            }
        }
        Ok(None) => Some(match mode {
            SetupMode::Required => {
                context.auxiliary.set_preview_setup_stage(
                    generation,
                    Some(PreviewSetupStage::AwaitingRestart),
                );
                restart_initial_setup(context)
            }
            SetupMode::Replay => {
                context.auxiliary.set_preview_setup_stage(generation, None);
                SetupOutcome::Saved(preview_settings(settings))
            }
        }),
        Err(error) => {
            lotus_windows::diagnostics::record_error(
                "settings.preview_setup_prepare",
                &error,
            );
            Some(SetupOutcome::Failed)
        }
    }
}

pub(super) fn complete_initial_setup(
    generation: u64,
    replies: &PreviewReplies,
    context: &mut SettingsEventContext<'_>,
) -> Result<(), AppError> {
    context
        .auxiliary
        .set_preview_setup_stage(generation, Some(PreviewSetupStage::AwaitingRestart));
    let outcome = restart_initial_setup(context);
    let restart_required = outcome == SetupOutcome::RestartRequired;
    let _ = replies.try_send(Reply::Setup(outcome));
    if restart_required {
        context
            .auxiliary
            .recover_preview_setup(context.dock_model.settings(), context.graphics)?;
    }
    Ok(())
}

fn restart_initial_setup(context: &SettingsEventContext<'_>) -> SetupOutcome {
    match restart_current_process(context.startup_mode) {
        Ok(()) => {
            request_exit(0);
            SetupOutcome::Restarting
        }
        Err(error) => {
            lotus_windows::diagnostics::record_error(
                "settings.preview_setup_restart",
                &error,
            );
            SetupOutcome::RestartRequired
        }
    }
}
