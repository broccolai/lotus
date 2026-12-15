use lotus_settings_protocol::{
    Reply, Request, SettingsChange, SetupMode, SetupOutcome, SupportOutcome,
};
use lotus_windows::graphics::DeviceState;
use lotus_windows::startup::StartupMode;
use lotus_windows::window_tracker::WindowTracker;

use super::settings_actions::execute_settings_action;
use super::settings_commit::{apply_persisted_settings, show_settings_persistence_failure};
use super::settings_setup::run_setup;
use super::settings_support::{complete_reset_lotus, run_preview_support};
use crate::app::integration::IntegrationRecovery;
use crate::app::modules::ModuleHost;
use crate::app::primary_dock::PrimaryDock;
use crate::app::settings::{
    PreviewReplies, SettingsCommand, merge_preview_settings, preview_settings,
};
use crate::app::settings_persistence::{
    PersistenceOperation, PersistenceOutcome, PersistenceRequestError, SettingsPersistence,
    SettingsSaveReason,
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
) -> Result<usize, AppError> {
    let events = context.auxiliary.drain_settings_events_up_to(limit);
    let drained = events.len();

    for event in events {
        let result = (|| {
            let intent = context.auxiliary.handle_settings_event(
                event,
                context.graphics,
                context.dock_model.items(),
            )?;
            match intent {
                None => Ok(()),
                Some(SettingsCommand::PasteQuery) => {
                    if let Ok(clipboard) = lotus_windows::clipboard::read_text() {
                        context
                            .auxiliary
                            .paste_settings_query(&clipboard, context.dock_model.items());
                    }
                    Ok(())
                }
                Some(SettingsCommand::Action(action)) => {
                    execute_settings_action(action, context)
                }
            }
        })();
        match result {
            Ok(()) => {}
            Err(error) if error.defer_for_graphics_recovery(context.graphics) => {}
            Err(error) => return Err(error),
        }
    }
    if drained < limit
        && let Some((generation, request, replies)) =
            context.auxiliary.settings_preview_request()
    {
        if context.auxiliary.preview_setup_stage().is_some()
            && !matches!(request, Request::Setup(_))
        {
            let _ = replies.try_send(Reply::Setup(SetupOutcome::Failed));
            return Ok(drained + 1);
        }
        match request {
            Request::Apply(change) => {
                apply_preview_settings(generation, &change, &replies, context);
            }
            Request::ChooseMascot => {
                let pick = context
                    .auxiliary
                    .pick_preview_mascot(context.settings_persistence.directory());
                let _ = replies.try_send(Reply::MascotPicked(pick));
            }
            Request::Apps(request) => {
                let page = context.auxiliary.preview_app_request(
                    request,
                    context.dock_model,
                    context.settings_persistence.directory(),
                );
                let _ = replies.try_send(Reply::Apps(page));
            }
            Request::Update(action) => context.auxiliary.settings_preview_update(
                action,
                context.dock_model.settings().update_channel,
                context.startup_mode,
            ),
            Request::Support(action) => run_preview_support(action, &replies, context),
            Request::Setup(action) => run_setup(generation, action, &replies, context),
        }
        return Ok(drained + 1);
    }
    Ok(drained)
}

fn apply_preview_settings(
    generation: u64,
    change: &SettingsChange,
    replies: &PreviewReplies,
    context: &mut SettingsEventContext<'_>,
) {
    let settings = context.dock_model.settings();
    let current = preview_settings(settings);
    let reply = if context.settings_persistence.restart_required() {
        Reply::Support(SupportOutcome::RestartRequired)
    } else if context.settings_persistence.has_pending_operation() {
        Reply::Busy
    } else if current != change.baseline {
        Reply::Conflict(current)
    } else {
        let mut candidate = if current == change.next {
            settings.clone()
        } else {
            let Some(candidate) = merge_preview_settings(
                settings,
                &change.baseline,
                &change.next,
                context.auxiliary.preview_imported_mascot(),
            ) else {
                let _ = replies.try_send(Reply::MascotExpired);
                return;
            };
            candidate
        };
        context.auxiliary.merge_preview_app_icons(&mut candidate);
        let candidate = match context.dock_model.prepare_settings(candidate) {
            Ok(Some(candidate)) => candidate,
            Ok(None) => {
                context
                    .auxiliary
                    .preview_app_icons_saved(generation, settings);
                let _ = replies.try_send(Reply::Applied(current));
                return;
            }
            Err(error) => {
                lotus_windows::diagnostics::record_error(
                    "settings.preview_prepare_failed",
                    &error,
                );
                let _ = replies.try_send(Reply::SaveFailed);
                return;
            }
        };
        let reason = SettingsSaveReason::PreviewSettings {
            generation,
            replies: replies.clone(),
        };
        match context.settings_persistence.request_save(reason, candidate) {
            Ok(()) => return,
            Err(PersistenceRequestError::Busy) => Reply::Busy,
            Err(PersistenceRequestError::Unavailable) => Reply::SaveFailed,
            Err(PersistenceRequestError::RestartRequired) => {
                Reply::Support(SupportOutcome::RestartRequired)
            }
        }
    };
    let _ = replies.try_send(reply);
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
        return if context.settings_persistence.has_pending_operation() {
            Ok(false)
        } else {
            context
                .auxiliary
                .recover_preview_setup(context.dock_model.settings(), context.graphics)
        };
    };
    lotus_windows::diagnostics::record_diagnostic(
        "settings.persistence_completion",
        &format!("operation_id={}", completion.operation_id),
    );
    match (completion.operation, completion.outcome) {
        (PersistenceOperation::Save { reason, settings }, PersistenceOutcome::Saved) => {
            let preview = match &reason {
                SettingsSaveReason::PreviewSettings {
                    generation,
                    replies,
                } => Some((*generation, replies.clone())),
                _ => None,
            };
            let replay = match &reason {
                SettingsSaveReason::PreviewSetup {
                    generation,
                    mode: SetupMode::Replay,
                    replies,
                } => Some((*generation, replies.clone())),
                _ => None,
            };
            apply_persisted_settings(reason, *settings, context)?;
            if let Some((generation, replies)) = preview {
                let applied = context.dock_model.settings();
                context
                    .auxiliary
                    .preview_app_icons_saved(generation, applied);
                let _ = replies.try_send(Reply::Applied(preview_settings(applied)));
            }
            if let Some((generation, replies)) = replay {
                context.auxiliary.set_preview_setup_stage(generation, None);
                let snapshot = preview_settings(context.dock_model.settings());
                let _ = replies.try_send(Reply::Setup(SetupOutcome::Saved(snapshot)));
            }
        }
        (PersistenceOperation::Save { reason, .. }, PersistenceOutcome::Failed(error)) => {
            match reason {
                SettingsSaveReason::Pin => {
                    lotus_windows::dialog::show_error(
                        context.primary_dock.window().handle(),
                        "Lotus",
                        &format!("Lotus could not save that pin.\n\n{error}"),
                    );
                }
                SettingsSaveReason::Reorder => {
                    lotus_windows::dialog::show_error(
                        context.primary_dock.window().handle(),
                        "Lotus",
                        &format!("Lotus could not save that dock order.\n\n{error}"),
                    );
                }
                SettingsSaveReason::Apply { .. } => {
                    show_settings_persistence_failure(
                        PersistenceOutcome::Failed(error),
                        context,
                    );
                }
                SettingsSaveReason::PreviewSettings { replies, .. } => {
                    lotus_windows::diagnostics::record_message(
                        "settings.preview_save_failed",
                        &error,
                    );
                    let _ = replies.try_send(Reply::SaveFailed);
                }
                SettingsSaveReason::PreviewSetup { replies, .. } => {
                    lotus_windows::diagnostics::record_message(
                        "settings.preview_setup_save",
                        &error,
                    );
                    let _ = replies.try_send(Reply::Setup(SetupOutcome::Failed));
                    context.auxiliary.recover_preview_setup(
                        context.dock_model.settings(),
                        context.graphics,
                    )?;
                }
            }
        }
        (PersistenceOperation::Save { .. }, PersistenceOutcome::Reset(_)) => {}
        (PersistenceOperation::Reset(origin), outcome) => {
            complete_reset_lotus(origin, outcome, context);
        }
    }
    Ok(true)
}
