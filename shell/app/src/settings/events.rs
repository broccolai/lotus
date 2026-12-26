use lotus_core::dock::DockItem;
use lotus_settings_protocol::{Reply, Request, SetupOutcome};
use lotus_windows::applications::window_tracker::WindowTracker;
use lotus_windows::graphics::DeviceState;
use lotus_windows::system::dialog::show_error;

use super::commit::apply_persisted_settings;
use super::pickers::{Response, Target};
use super::setup::submit_setup;
use super::support::{complete_reset_lotus, support};
use crate::ShellRuntime;
use crate::desktop::recovery::IntegrationRecovery;
use crate::features::dock::DockRuntime;
use crate::features::dock::primary::PrimaryDock;
use crate::settings::persistence::{PersistenceCompletion, SettingsSaveReason};

pub(crate) struct SettingsEventContext<'a> {
    pub(crate) primary_dock: &'a mut PrimaryDock,
    pub(crate) graphics: &'a mut DeviceState,
    pub(crate) window_tracker: &'a mut WindowTracker,
    pub(crate) dock_model: &'a mut DockRuntime,
    pub(crate) shell: &'a mut ShellRuntime,
    pub(crate) integration: &'a mut IntegrationRecovery,
}

pub(crate) fn drain_settings_event(context: &mut SettingsEventContext<'_>) -> Option<()> {
    let shell = &mut *context.shell;
    let persistence = &shell.persistence;
    let window = &mut shell.settings.window;
    let (generation, request, replies) = window.next()?;
    // Onboarding accepts only Setup, and regular sessions cannot submit it.
    let reply = match (window.first_run(), request) {
        (_, Request::Opened(_)) => None,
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
        (false, request @ (Request::ChooseMascot | Request::Apps(_))) => {
            let items = context.dock_model.items();
            let target = if let Request::Apps(request) = request {
                window
                    .images()?
                    .apps_for_request()
                    .request(
                        request,
                        &shell.applied,
                        &shell.applications.snapshot(),
                        items,
                    )
                    .map(|key| key.map(Target::Icon))
            } else {
                Ok(Some(Target::Mascot))
            };
            let response = match target {
                Ok(Some(target)) => {
                    let owner = window.foreground_owner();
                    window.images()?.pick(
                        generation,
                        target,
                        owner,
                        persistence.directory(),
                    )
                }
                Ok(None) => Some(Response::Apps(None)),
                Err(issue) => Some(Response::Apps(Some(issue))),
            };
            response.and_then(|response| image_reply(shell, items, generation, response))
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
            support(action, &replies, context).map(Reply::Support)
        }
    };
    // Deferred operations own their replies.
    if let Some(reply) = reply {
        let _ = replies.try_send(reply);
    }
    Some(())
}

fn image_reply(
    shell: &mut ShellRuntime,
    items: &[DockItem],
    generation: u64,
    response: Response,
) -> Option<Reply> {
    Some(match response {
        Response::Mascot(result) => Reply::MascotPicked(result),
        Response::Apps(issue) => {
            let apps = &mut shell.settings.window.images()?.apps;
            let icons =
                apps.request_thumbnails(generation, &shell.applications.snapshot(), items);
            shell.settings.icon_hydrator.request_settings(icons);
            Reply::Apps(apps.page(issue))
        }
    })
}

fn drain_image_import(context: &mut SettingsEventContext<'_>) {
    let shell = &mut *context.shell;
    let window = &mut shell.settings.window;
    if window.disconnected() {
        return;
    }
    if let Some((generation, _)) = window.update_target()
        && let Some(response) = window.images().and_then(|images| images.drain(generation))
        && let Some(reply) =
            image_reply(shell, context.dock_model.items(), generation, response)
        && let Some((_, replies)) = shell.settings.window.update_target()
    {
        let _ = replies.try_send(reply);
    }
}

pub(crate) fn apply_persistence_completion(context: &mut SettingsEventContext<'_>) -> bool {
    // Budgeted event draining may leave edits queued after the disk write ends.
    // Apply them before deciding whether a restart can safely discard the draft.
    if context.shell.has_pending_settings_events() {
        return false;
    }
    drain_image_import(context);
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
