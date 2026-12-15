use std::path::PathBuf;

use lotus_settings_protocol::{Reply, SupportAction, SupportOutcome};
use lotus_windows::dialog::{confirm_reset_settings, show_error, show_information};
use lotus_windows::interaction::request_exit;
use lotus_windows::{WindowHandle, startup as startup_registration};

use super::settings_commit::restart_current_process;
use super::settings_events::SettingsEventContext;
use crate::app::integration::{
    IntegrationRecoveryContext, IntegrationRecoveryOutcome, IntegrationRecoverySource,
};
use crate::app::settings::PreviewReplies;
use crate::app::settings_persistence::{
    PersistenceOutcome, PersistenceRequestError, SettingsResetOrigin,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ExportKind {
    Settings,
    Diagnostics,
}

impl ExportKind {
    const fn title(self) -> &'static str {
        match self {
            Self::Settings => "Lotus Settings",
            Self::Diagnostics => "Lotus diagnostics",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Diagnostics => "diagnostics",
        }
    }
}

pub(super) fn export_from_native(kind: ExportKind, context: &SettingsEventContext<'_>) {
    let owner = context.auxiliary.settings_owner();
    match export_file(kind, owner, context) {
        Ok(Some(destination)) => {
            let message = match kind {
                ExportKind::Settings => "Settings exported successfully.",
                ExportKind::Diagnostics => "Debug snapshot saved.",
            };
            show_information(
                owner,
                kind.title(),
                &format!("{message}\n\n{}", destination.display()),
            );
        }
        Ok(None) => {}
        Err(error) => show_error(owner, kind.title(), &error),
    }
}

fn export_file(
    kind: ExportKind,
    owner: WindowHandle,
    context: &SettingsEventContext<'_>,
) -> Result<Option<PathBuf>, String> {
    let report =
        (kind == ExportKind::Diagnostics).then(|| super::debug_snapshot::capture(context));
    let destination = match &report {
        Some(report) => lotus_windows::settings_file::choose_diagnostics_export_path(
            owner,
            report.suggested_file_name(),
        ),
        None => lotus_windows::settings_file::choose_export_path(owner),
    }
    .map_err(|error| {
        lotus_windows::diagnostics::record_error(
            &format!("{}.export_dialog_failed", kind.name()),
            &error,
        );
        format!(
            "Lotus could not open the {} export dialog.\n\n{error}",
            kind.name()
        )
    })?;
    let Some(destination) = destination else {
        return Ok(None);
    };
    let result = match report {
        Some(report) => context
            .settings_persistence
            .validate_export_destination(&destination)
            .map_err(|error| error.to_string())
            .and_then(|()| {
                report
                    .write_to(&destination)
                    .map_err(|error| error.to_string())
            }),
        None => context
            .settings_persistence
            .export(context.dock_model.settings(), &destination)
            .map_err(|error| error.to_string()),
    };
    result.map_err(|error| {
        lotus_windows::diagnostics::record_message(
            &format!("{}.export_failed", kind.name()),
            &error,
        );
        format!("Lotus could not export {}.\n\n{error}", kind.name())
    })?;
    lotus_windows::diagnostics::record_diagnostic(
        &format!("{}.exported", kind.name()),
        "export completed",
    );
    Ok(Some(destination))
}

pub(super) fn restart_integration(
    context: &mut SettingsEventContext<'_>,
) -> IntegrationRecoveryOutcome {
    context.integration.recover(
        IntegrationRecoverySource::Settings,
        &mut IntegrationRecoveryContext {
            primary_dock: context.primary_dock,
            graphics: context.graphics,
            window_tracker: context.window_tracker,
            dock_model: context.dock_model,
            auxiliary: context.auxiliary,
        },
    )
}

pub(super) fn run_preview_support(
    action: SupportAction,
    replies: &PreviewReplies,
    context: &mut SettingsEventContext<'_>,
) {
    if let Some(outcome) = preview_support(action, replies, context) {
        let _ = replies.try_send(Reply::Support(outcome));
    }
}

fn preview_support(
    action: SupportAction,
    replies: &PreviewReplies,
    context: &mut SettingsEventContext<'_>,
) -> Option<SupportOutcome> {
    let Some(owner) = context.auxiliary.preview_foreground_owner() else {
        return Some(SupportOutcome::BringToFront);
    };
    if context.settings_persistence.restart_required() {
        return Some(if action == SupportAction::FinishReset {
            finish_preview_reset(context)
        } else {
            SupportOutcome::RestartRequired
        });
    }
    Some(match action {
        SupportAction::ExportSettings | SupportAction::ExportDiagnostics => {
            let kind = if action == SupportAction::ExportSettings {
                ExportKind::Settings
            } else {
                ExportKind::Diagnostics
            };
            match export_file(kind, owner, context) {
                Ok(Some(_)) => SupportOutcome::Exported,
                Ok(None) => SupportOutcome::Canceled,
                Err(_) => SupportOutcome::Failed,
            }
        }
        SupportAction::RestartIntegration => match restart_integration(context) {
            IntegrationRecoveryOutcome::Disabled => SupportOutcome::Unavailable,
            IntegrationRecoveryOutcome::Recovered => SupportOutcome::Recovered,
            IntegrationRecoveryOutcome::Degraded => SupportOutcome::Degraded,
        },
        SupportAction::OpenSetup => {
            if context
                .auxiliary
                .begin_preview_setup(context.dock_model.settings())
            {
                return None;
            }
            SupportOutcome::Failed
        }
        SupportAction::Reset => match context
            .settings_persistence
            .request_reset(SettingsResetOrigin::Preview(replies.clone()))
        {
            Ok(()) => return None,
            Err(PersistenceRequestError::Busy) => SupportOutcome::Busy,
            Err(PersistenceRequestError::Unavailable) => SupportOutcome::Failed,
            Err(PersistenceRequestError::RestartRequired) => {
                SupportOutcome::RestartRequired
            }
        },
        SupportAction::FinishReset => SupportOutcome::Unavailable,
    })
}

pub(super) fn reset_lotus(context: &mut SettingsEventContext<'_>) {
    let owner = context.auxiliary.settings_owner();
    if !confirm_reset_settings(owner) {
        return;
    }
    if let Err(error) = context
        .settings_persistence
        .request_reset(SettingsResetOrigin::Native)
    {
        lotus_windows::diagnostics::record_message(
            "settings.reset_request_rejected",
            error.message(),
        );
        show_error(owner, "Reset Lotus safely", error.message());
    }
}

pub(super) fn complete_reset_lotus(
    origin: SettingsResetOrigin,
    outcome: PersistenceOutcome,
    context: &SettingsEventContext<'_>,
) {
    let owner = context.auxiliary.settings_owner();
    let reset = match outcome {
        PersistenceOutcome::Reset(reset) => *reset,
        PersistenceOutcome::Failed(error) => {
            lotus_windows::diagnostics::record_message("settings.reset_failed", &error);
            match origin {
                SettingsResetOrigin::Native => show_error(
                    owner,
                    "Reset Lotus safely",
                    &format!("Lotus could not reset your settings.\n\n{error}"),
                ),
                SettingsResetOrigin::Preview(replies) => {
                    let _ = replies.try_send(Reply::Support(SupportOutcome::Failed));
                }
            }
            return;
        }
        PersistenceOutcome::Saved => return,
    };
    lotus_windows::diagnostics::record_diagnostic(
        "settings.reset_persisted",
        &format!("backup_path={}", reset.backup_path.display()),
    );
    if context.startup_registration_allowed
        && let Err(error) = startup_registration::sync(reset.settings.start_with_windows)
    {
        lotus_windows::diagnostics::record_error(
            "settings.reset_startup_sync_failed",
            &error,
        );
        if matches!(origin, SettingsResetOrigin::Native) {
            show_error(
                owner,
                "Reset Lotus safely",
                &format!(
                    "Lotus reset its settings, but could not update Windows startup. The reset will still take effect after restart.\n\nBackup: {}\n\n{error}",
                    reset.backup_path.display(),
                ),
            );
        }
    }
    match origin {
        SettingsResetOrigin::Preview(replies) => {
            let outcome = finish_preview_reset(context);
            let _ = replies.try_send(Reply::Support(outcome));
        }
        SettingsResetOrigin::Native => {
            match restart_current_process(context.startup_mode) {
                Ok(()) => request_exit(0),
                Err(error) => {
                    lotus_windows::diagnostics::record_error(
                        "settings.reset_restart_failed",
                        &error,
                    );
                    show_error(
                        owner,
                        "Reset Lotus safely",
                        &format!(
                            "Lotus reset its settings and kept a backup, but could not restart. The reset will take effect the next time Lotus starts.\n\nBackup: {}\n\n{error}",
                            reset.backup_path.display(),
                        ),
                    );
                }
            }
        }
    }
}

fn finish_preview_reset(context: &SettingsEventContext<'_>) -> SupportOutcome {
    match restart_current_process(context.startup_mode) {
        Ok(()) => {
            request_exit(0);
            SupportOutcome::Restarting
        }
        Err(error) => {
            lotus_windows::diagnostics::record_error(
                "settings.reset_restart_failed",
                &error,
            );
            SupportOutcome::RestartRequired
        }
    }
}
