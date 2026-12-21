use lotus_settings_protocol::{Reply, Request, SetupOutcome, SupportAction};
use lotus_windows::applications::window_tracker::WindowTracker;
use lotus_windows::graphics::DeviceState;
use lotus_windows::system::dialog::show_error;

use super::commit::apply_persisted_settings;
use super::setup::submit_setup;
use super::support::{complete_reset_lotus, support};
use crate::ShellRuntime;
use crate::desktop::recovery::IntegrationRecovery;
use crate::features::dock::DockRuntime;
use crate::features::dock::primary::PrimaryDock;
use crate::presentation::PresentationChange;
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
    let shell = &mut *context.shell;
    let persistence = &shell.persistence;
    let window = &mut shell.settings.window;
    let (generation, request, replies) = window.next()?;
    let mut presentation = PresentationChange::None;
    // Onboarding accepts only Setup, and regular sessions cannot submit it.
    let reply = match (window.first_run(), request) {
        (true, Request::Setup(action)) => {
            submit_setup(&shell.applied, persistence, action, &replies).map(Reply::Setup)
        }
        (true, _) | (false, Request::Setup(_)) => Some(Reply::Setup(SetupOutcome::Failed)),
        (false, Request::Apply(change)) => window.apply(
            generation,
            &change,
            &replies,
            &shell.applied,
            persistence,
            shell.session.profile,
        ),
        (false, Request::ChooseMascot) => Some(Reply::MascotPicked(
            window.pick_mascot(persistence.directory()),
        )),
        (false, Request::Apps(request)) => {
            let catalog = shell.applications.snapshot();
            let (page, icons) = window.app_request(
                request,
                &shell.applied,
                &catalog,
                context.dock_model.items(),
                persistence.directory(),
            );
            shell.settings.icon_hydrator.request_settings(icons);
            Some(Reply::Apps(page))
        }
        (false, Request::Update(action)) => {
            shell.settings.updates.handle_action(
                window,
                action,
                shell.applied.update_channel,
                &shell.session,
            );
            None
        }
        (false, Request::Support(action)) => {
            if action == SupportAction::RestartIntegration {
                presentation = PresentationChange::Frame;
            }
            support(action, &replies, context).map(Reply::Support)
        }
    };
    // Deferred operations own their replies.
    if let Some(reply) = reply {
        let _ = replies.try_send(reply);
    }
    Some(presentation)
}

pub(crate) fn apply_persistence_completion(context: &mut SettingsEventContext<'_>) -> bool {
    // Budgeted event draining may leave edits queued after the disk write ends.
    // Apply them before deciding whether a restart can safely discard the draft.
    if context.shell.has_pending_settings_events() {
        return false;
    }
    let Some(completion) = context.shell.persistence.drain_completion() else {
        if !context.shell.persistence.has_pending_operation() {
            context
                .shell
                .settings
                .handle_disconnect(&context.shell.applied);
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
                    let shell = &mut *context.shell;
                    shell
                        .settings
                        .window
                        .app_icons_saved(generation, &shell.applied);
                    let _ = replies.try_send(Reply::Applied(shell.applied.as_ref().into()));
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
            }
        },
        PersistenceCompletion::Reset { replies, result } => {
            complete_reset_lotus(&replies, result, context);
        }
    }
    if !context.shell.persistence.restart_required() {
        context
            .shell
            .settings
            .handle_disconnect(&context.shell.applied);
    }
    changed
}
