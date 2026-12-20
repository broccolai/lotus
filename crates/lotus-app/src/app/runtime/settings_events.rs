use lotus_settings_protocol::{Reply, SetupOutcome, SupportAction};
use lotus_windows::graphics::DeviceState;
use lotus_windows::window_tracker::WindowTracker;

use super::settings_commit::apply_persisted_settings;
use super::settings_support::{complete_reset_lotus, run_support};
use crate::app::DockRuntime;
use crate::app::integration::IntegrationRecovery;
use crate::app::modules::settings::SettingsEvent;
use crate::app::modules::{PresentationChange, ShellRuntime};
use crate::app::primary_dock::PrimaryDock;
use crate::app::settings_persistence::{PersistenceCompletion, SettingsSaveReason};

pub(super) struct SettingsEventContext<'a> {
    pub(super) primary_dock: &'a mut PrimaryDock,
    pub(super) graphics: &'a mut DeviceState,
    pub(super) window_tracker: &'a mut WindowTracker,
    pub(super) dock_model: &'a mut DockRuntime,
    pub(super) shell: &'a mut ShellRuntime,
    pub(super) integration: &'a mut IntegrationRecovery,
}

pub(super) fn drain_settings_event(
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

pub(super) fn apply_persistence_completion(context: &mut SettingsEventContext<'_>) -> bool {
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
                changed = true;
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
                context.shell.handle_settings_disconnect();
            }
        },
        PersistenceCompletion::Reset { replies, result } => {
            complete_reset_lotus(&replies, result, context);
        }
    }
    changed
}
