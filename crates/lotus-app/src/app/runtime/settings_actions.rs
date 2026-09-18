use lotus_settings::scene::SettingsAction;
use lotus_windows::activation::launch_target;
use lotus_windows::dialog::show_error;

use super::settings_commit::{
    SettingsApplyMode, apply_changed_settings, apply_color_outcome,
};
use super::settings_events::SettingsEventContext;
use super::settings_support::{export_diagnostics, export_settings, reset_lotus};
use super::update_events;
use crate::app::AppError;
use crate::app::integration::{IntegrationRecoveryContext, IntegrationRecoverySource};
use crate::app::modules::ModuleHost;
use crate::app::settings::{ApplicationIconOutcome, ColorTarget};

pub(super) fn execute_settings_action(
    action: SettingsAction,
    context: &mut SettingsEventContext<'_>,
) -> Result<(), AppError> {
    match action {
        SettingsAction::None => Ok(()),
        SettingsAction::Changed => {
            handle_changed_settings(context);
            context.auxiliary.invalidate_settings();
            Ok(())
        }
        SettingsAction::RefreshPresentation => {
            context.auxiliary.invalidate_settings();
            Ok(())
        }
        SettingsAction::Reverted | SettingsAction::OpenApplications => {
            refresh_application_manager(context);
            context.auxiliary.invalidate_settings();
            Ok(())
        }
        action @ (SettingsAction::ChooseBackgroundColor
        | SettingsAction::ChooseAccentColor
        | SettingsAction::ChooseForegroundColor) => {
            choose_color(&action, context.auxiliary);
            Ok(())
        }
        SettingsAction::ChooseInterfaceFont => {
            context.auxiliary.open_settings_font_picker();
            Ok(())
        }
        SettingsAction::ChooseMascotImage => {
            let settings_directory = context.settings_persistence.directory();
            context
                .auxiliary
                .choose_settings_mascot_image(settings_directory);
            context.auxiliary.invalidate_settings();
            Ok(())
        }
        SettingsAction::ChooseApplicationIcon(id) => {
            let settings_directory = context.settings_persistence.directory();
            let outcome = context
                .auxiliary
                .choose_settings_application_icon(&id, settings_directory);
            if let ApplicationIconOutcome::Updated = outcome {
                context.auxiliary.clear_icon_caches();
                refresh_application_manager(context);
                context.auxiliary.invalidate_settings();
            }
            Ok(())
        }
        SettingsAction::ResetApplicationIcon(id) => {
            context.auxiliary.reset_application_icon_override(&id);
            context.auxiliary.clear_icon_caches();
            refresh_application_manager(context);
            context.auxiliary.invalidate_settings();
            Ok(())
        }
        action @ (SettingsAction::CheckForUpdates
        | SettingsAction::CancelUpdate
        | SettingsAction::AcceptUpdate) => {
            execute_update_action(&action, context.auxiliary, context.startup_mode);
            Ok(())
        }
        SettingsAction::ViewUpdateNotes => {
            open_update_notes(context.auxiliary);
            Ok(())
        }
        SettingsAction::RestartIntegration => {
            context.integration.recover(
                IntegrationRecoverySource::Settings,
                &mut IntegrationRecoveryContext {
                    primary_dock: context.primary_dock,
                    graphics: context.graphics,
                    window_tracker: context.window_tracker,
                    dock_model: context.dock_model,
                    auxiliary: context.auxiliary,
                },
            );
            Ok(())
        }
        SettingsAction::ReplaySetup => context.auxiliary.open_onboarding(
            context.dock_model.settings(),
            false,
            context.graphics,
        ),
        SettingsAction::ExportSettings => {
            export_settings(context);
            Ok(())
        }
        SettingsAction::ExportDiagnostics => {
            export_diagnostics(context);
            Ok(())
        }
        SettingsAction::ResetLotus => {
            reset_lotus(context);
            Ok(())
        }
        SettingsAction::Close => {
            if !context.auxiliary.onboarding_required_for_close() {
                context.auxiliary.hide_settings();
            }
            Ok(())
        }
        SettingsAction::Apply(next) => {
            apply_changed_settings(*next, context, SettingsApplyMode::Ordinary).map(|_| ())
        }
        SettingsAction::CompleteOnboarding(next) => {
            let initial_setup = context.auxiliary.onboarding_required_for_close();
            let mode = if initial_setup {
                SettingsApplyMode::OnboardingRestart
            } else {
                SettingsApplyMode::Ordinary
            };
            let started = apply_changed_settings(*next, context, mode)?;
            if !initial_setup && started {
                context.auxiliary.hide_settings();
            }
            Ok(())
        }
    }
}

fn choose_color(action: &SettingsAction, auxiliary: &mut ModuleHost) {
    let target = match action {
        SettingsAction::ChooseBackgroundColor => ColorTarget::Background,
        SettingsAction::ChooseAccentColor => ColorTarget::Accent,
        SettingsAction::ChooseForegroundColor => ColorTarget::Foreground,
        _ => return,
    };
    apply_color_outcome(target, auxiliary);
}

fn open_update_notes(auxiliary: &ModuleHost) {
    let Some(url) = auxiliary.pending_update_page_url() else {
        return;
    };
    if let Err(error) = launch_target(url, None) {
        lotus_windows::diagnostics::record_error("update.release_notes_open", &error);
        show_error(
            auxiliary.settings_owner(),
            "Lotus Update",
            &format!("Lotus could not open the release notes.\n\n{error}"),
        );
    }
}

fn execute_update_action(
    action: &SettingsAction,
    auxiliary: &mut ModuleHost,
    mode: lotus_windows::startup::StartupMode,
) {
    match action {
        SettingsAction::CheckForUpdates => {
            update_events::start_update_check(auxiliary, mode);
        }
        SettingsAction::CancelUpdate => update_events::cancel_update(auxiliary),
        SettingsAction::AcceptUpdate => update_events::accept_update(auxiliary, mode),
        _ => {}
    }
}

fn handle_changed_settings(context: &mut SettingsEventContext<'_>) {
    if !context.auxiliary.settings_on_apps_page() {
        return;
    }
    if context.auxiliary.application_catalog_is_empty() {
        refresh_application_manager(context);
    } else {
        hydrate_application_previews(context);
    }
}

pub(super) fn refresh_application_manager(context: &mut SettingsEventContext<'_>) {
    context
        .auxiliary
        .refresh_application_manager(context.dock_model.items());
}

fn hydrate_application_previews(context: &mut SettingsEventContext<'_>) {
    context
        .auxiliary
        .hydrate_application_previews(context.dock_model.items());
}
