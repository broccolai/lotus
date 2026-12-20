use lotus_settings_protocol::{Reply, SetupOutcome, SupportAction};
use lotus_windows::applications::window_tracker::WindowTracker;
use lotus_windows::graphics::DeviceState;
use lotus_windows::system::dialog::show_error;

use super::commit::apply_persisted_settings;
use super::support::{complete_reset_lotus, run_support};
use crate::ShellRuntime;
use crate::desktop::recovery::IntegrationRecovery;
use crate::features::dock::DockRuntime;
use crate::features::dock::primary::PrimaryDock;
use crate::presentation::PresentationChange;
use crate::settings::SettingsEvent;
use crate::settings::persistence::{PersistenceCompletion, SettingsSaveReason};

pub(crate) struct SettingsEventContext<'a> {
    pub(crate) primary_dock: &'a mut PrimaryDock,
    pub(crate) graphics: &'a mut DeviceState,
    pub(crate) window_tracker: &'a mut WindowTracker,
    pub(crate) dock_model: &'a mut DockRuntime,
    pub(crate) shell: &'a mut ShellRuntime,
    pub(crate) integration: &'a mut IntegrationRecovery,
}

pub(crate) fn drain_settings_event(
    context: &mut SettingsEventContext<'_>,
) -> Option<PresentationChange> {
    let event = context
        .shell
        .dispatch_settings_request(context.dock_model.items())?;
    // Ordinary edits affect the shell only when a durable write completes.
    if let SettingsEvent::Support(action, replies) = event {
        run_support(action, &replies, context);
        if action == SupportAction::RestartIntegration {
            return Some(PresentationChange::Frame);
        }
    }
    Some(PresentationChange::None)
}

pub(crate) fn apply_persistence_completion(context: &mut SettingsEventContext<'_>) -> bool {
    // Budgeted event draining may leave edits queued after the disk write ends.
    // Apply them before deciding whether a restart can safely discard the draft.
    if context.shell.has_pending_settings_events() {
        return false;
    }
    let Some(completion) = context.shell.persistence.drain_completion() else {
        if !context.shell.persistence.has_pending_operation() {
            context.shell.handle_settings_disconnect();
        }
        return false;
    };
    let mut changed = false;
    match completion {
        PersistenceCompletion::Saved { reason, settings } => {
            changed = apply_persisted_settings(&reason, settings.into_settings(), context);
            match reason {
                SettingsSaveReason::Apply {
                    generation,
                    replies,
                } => {
                    context.shell.settings_applied(generation, &replies);
                }
                SettingsSaveReason::Setup { replies } => {
                    let _ = replies.try_send(Reply::Setup(SetupOutcome::Saved));
                }
                SettingsSaveReason::Pin | SettingsSaveReason::Reorder => {}
            }
        }
        PersistenceCompletion::SaveFailed { reason, error } => match reason {
            SettingsSaveReason::Pin => {
                show_error(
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
                changed = true;
                show_error(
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
                context.shell.handle_settings_disconnect();
            }
        },
        PersistenceCompletion::Reset { replies, result } => {
            complete_reset_lotus(&replies, result, context);
        }
    }
    changed
}
