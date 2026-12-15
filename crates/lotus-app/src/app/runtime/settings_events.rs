use lotus_settings_protocol::{Reply, SetupOutcome};
use lotus_windows::graphics::DeviceState;
use lotus_windows::interaction::request_exit;
use lotus_windows::startup::StartupMode;
use lotus_windows::window_tracker::WindowTracker;

use super::settings_commit::{apply_persisted_settings, restart_current_process};
use super::settings_support::{complete_reset_lotus, run_support};
use crate::app::integration::IntegrationRecovery;
use crate::app::modules::ModuleHost;
use crate::app::modules::settings::SettingsEvent;
use crate::app::primary_dock::PrimaryDock;
use crate::app::settings_persistence::{
    PersistenceCompletion, SettingsPersistence, SettingsSaveReason,
};
use crate::app::{AppError, DockRuntime};

pub(super) struct SettingsEventContext<'a> {
    pub(super) primary_dock: &'a mut PrimaryDock,
    pub(super) graphics: &'a mut DeviceState,
    pub(super) window_tracker: &'a mut WindowTracker,
    pub(super) dock_model: &'a mut DockRuntime,
    pub(super) auxiliary: &'a mut ModuleHost,
    pub(super) integration: &'a mut IntegrationRecovery,
    pub(super) settings_persistence: &'a SettingsPersistence,
    pub(super) startup_mode: StartupMode,
    pub(super) startup_registration_allowed: bool,
}

pub(super) fn drain_settings_events_up_to(
    context: &mut SettingsEventContext<'_>,
    limit: usize,
) -> usize {
    if limit == 0 {
        return 0;
    }
    let Some(event) = context.auxiliary.dispatch_settings_request(
        context.dock_model,
        context.settings_persistence,
        context.startup_mode,
    ) else {
        return 0;
    };
    handle_settings_event(event, context);
    1
}

fn handle_settings_event(event: SettingsEvent, context: &mut SettingsEventContext<'_>) {
    match event {
        SettingsEvent::Handled => {}
        SettingsEvent::Support(action, replies) => run_support(action, &replies, context),
        SettingsEvent::RestartSetup(replies) => {
            let outcome = restart_initial_setup(context);
            let restart_required = outcome == SetupOutcome::RestartRequired;
            let _ = replies.try_send(Reply::Setup(outcome));
            if restart_required {
                context.auxiliary.handle_settings_disconnect();
            }
        }
    }
}

fn restart_initial_setup(context: &SettingsEventContext<'_>) -> SetupOutcome {
    match restart_current_process(context.startup_mode) {
        Ok(()) => {
            request_exit(0);
            SetupOutcome::Restarting
        }
        Err(error) => {
            lotus_windows::diagnostics::record_error("settings.setup_restart", &error);
            SetupOutcome::RestartRequired
        }
    }
}

pub(super) fn apply_persistence_completion(
    context: &mut SettingsEventContext<'_>,
) -> Result<bool, AppError> {
    // Budgeted event draining may leave edits queued after the disk write ends.
    // Apply them before deciding whether a restart can safely discard the draft.
    if context.auxiliary.has_pending_settings_events() {
        return Ok(false);
    }
    let Some(completion) = context.settings_persistence.drain_completion() else {
        return Ok(!context.settings_persistence.has_pending_operation()
            && context.auxiliary.handle_settings_disconnect());
    };
    match completion {
        PersistenceCompletion::Saved { reason, settings } => {
            apply_persisted_settings(&reason, *settings, context)?;
            match reason {
                SettingsSaveReason::Apply {
                    generation,
                    replies,
                } => {
                    context.auxiliary.settings_applied(
                        generation,
                        &replies,
                        context.dock_model.settings(),
                    );
                }
                SettingsSaveReason::Setup {
                    generation,
                    mode,
                    replies,
                } => {
                    let event = context.auxiliary.setup_saved(
                        generation,
                        mode,
                        replies,
                        context.dock_model.settings(),
                    );
                    handle_settings_event(event, context);
                }
                SettingsSaveReason::Pin | SettingsSaveReason::Reorder => {}
            }
        }
        PersistenceCompletion::SaveFailed { reason, error } => match reason {
            SettingsSaveReason::Pin => {
                lotus_windows::dialog::show_error(
                    context.primary_dock.window().handle(),
                    "Lotus",
                    &format!("Lotus could not save that pin.\n\n{error}"),
                );
            }
            SettingsSaveReason::Reorder => {
                context
                    .dock_model
                    .rollback_reorder(context.window_tracker.current_windows());
                context.primary_dock.invalidate();
                lotus_windows::dialog::show_error(
                    context.primary_dock.window().handle(),
                    "Lotus",
                    &format!("Lotus could not save that dock order.\n\n{error}"),
                );
            }
            SettingsSaveReason::Apply { replies, .. } => {
                lotus_windows::diagnostics::record_message("settings.save_failed", &error);
                let _ = replies.try_send(Reply::SaveFailed);
            }
            SettingsSaveReason::Setup { replies, .. } => {
                lotus_windows::diagnostics::record_message("settings.setup_save", &error);
                let _ = replies.try_send(Reply::Setup(SetupOutcome::Failed));
                context.auxiliary.handle_settings_disconnect();
            }
        },
        PersistenceCompletion::Reset { replies, result } => {
            complete_reset_lotus(&replies, result, context);
        }
    }
    Ok(true)
}
