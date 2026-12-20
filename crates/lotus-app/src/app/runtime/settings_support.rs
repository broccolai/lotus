use std::path::PathBuf;

use lotus_settings_protocol::{Reply, SupportAction, SupportOutcome};
use lotus_windows::WindowHandle;

use super::settings_events::SettingsEventContext;
use crate::app::integration::{
    IntegrationRecoveryContext, IntegrationRecoveryOutcome, IntegrationRecoverySource,
};
use crate::app::modules::settings::SettingsReplies;
use crate::app::settings_persistence::PersistenceRequestError;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ExportKind {
    Settings,
    Diagnostics,
}

impl ExportKind {
    const fn name(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Diagnostics => "diagnostics",
        }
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
            match kind {
                ExportKind::Settings => "settings.export_dialog_failed",
                ExportKind::Diagnostics => "diagnostics.export_dialog_failed",
            },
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
            .shell
            .persistence
            .validate_export_destination(&destination)
            .map_err(|error| error.to_string())
            .and_then(|()| {
                report
                    .write_to(&destination)
                    .map_err(|error| error.to_string())
            }),
        None => context
            .shell
            .persistence
            .export(context.shell.preferences(), &destination)
            .map_err(|error| error.to_string()),
    };
    result.map_err(|error| {
        lotus_windows::diagnostics::record_message(
            match kind {
                ExportKind::Settings => "settings.export_failed",
                ExportKind::Diagnostics => "diagnostics.export_failed",
            },
            &error,
        );
        format!("Lotus could not export {}.\n\n{error}", kind.name())
    })?;
    lotus_windows::diagnostics::record_diagnostic(
        match kind {
            ExportKind::Settings => "settings.exported",
            ExportKind::Diagnostics => "diagnostics.exported",
        },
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
            shell: context.shell,
        },
    )
}

pub(super) fn run_support(
    action: SupportAction,
    replies: &SettingsReplies,
    context: &mut SettingsEventContext<'_>,
) {
    if let Some(outcome) = support(action, replies, context) {
        let _ = replies.try_send(Reply::Support(outcome));
    }
}

fn support(
    action: SupportAction,
    replies: &SettingsReplies,
    context: &mut SettingsEventContext<'_>,
) -> Option<SupportOutcome> {
    let Some(owner) = context.shell.settings_foreground_owner() else {
        return Some(SupportOutcome::BringToFront);
    };
    if context.shell.persistence.restart_required() {
        return Some(if action == SupportAction::FinishReset {
            finish_reset(context)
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
        SupportAction::Reset => {
            match context.shell.persistence.request_reset(replies.clone()) {
                Ok(()) => return None,
                Err(PersistenceRequestError::Busy) => SupportOutcome::Busy,
                Err(PersistenceRequestError::Unavailable) => SupportOutcome::Failed,
                Err(PersistenceRequestError::RestartRequired) => {
                    SupportOutcome::RestartRequired
                }
            }
        }
        SupportAction::FinishReset => SupportOutcome::Unavailable,
    })
}

pub(super) fn complete_reset_lotus(
    replies: &SettingsReplies,
    outcome: Result<Box<lotus_core::settings::SettingsReset>, String>,
    context: &SettingsEventContext<'_>,
) {
    let reset = match outcome {
        Ok(reset) => *reset,
        Err(error) => {
            lotus_windows::diagnostics::record_message("settings.reset_failed", &error);
            let _ = replies.try_send(Reply::Support(SupportOutcome::Failed));
            return;
        }
    };
    lotus_windows::diagnostics::record_diagnostic(
        "settings.reset_persisted",
        &format!("backup_path={}", reset.backup_path.display()),
    );
    let outcome = finish_reset(context);
    let _ = replies.try_send(Reply::Support(outcome));
}

fn finish_reset(context: &SettingsEventContext<'_>) -> SupportOutcome {
    match context.shell.session.restart() {
        Ok(()) => SupportOutcome::Restarting,
        Err(error) => {
            lotus_windows::diagnostics::record_error(
                "settings.reset_restart_failed",
                &error,
            );
            SupportOutcome::RestartRequired
        }
    }
}
