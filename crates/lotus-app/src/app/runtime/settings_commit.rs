use lotus_core::settings::DockSettings;
use lotus_dock::model::SettingsImpact;
use lotus_settings::scene::SettingsSubmission;
use lotus_settings_protocol::SetupMode;
use lotus_windows::dialog::show_error;
use lotus_windows::graphics::DeviceState;
use lotus_windows::interaction::request_exit;
use lotus_windows::startup::StartupMode;
use lotus_windows::{WindowHandle, startup as startup_registration};

use super::presentation::{apply_fullscreen_visibility, present_dock_change};
use super::settings_events::SettingsEventContext;
use super::settings_setup::complete_initial_setup;
use crate::app::modules::ModuleHost;
use crate::app::settings::{ColorOutcome, ColorTarget};
use crate::app::settings_persistence::{
    PersistenceOutcome, PersistenceRequestError, SettingsSaveReason,
};
use crate::app::{AppError, DockRuntime, RestartError};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SettingsApplyMode {
    Ordinary,
    OnboardingRestart,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SettingsEffects {
    change: SettingsChangeKind,
    restart: RestartDisposition,
    applications: ApplicationManagerRefresh,
    presentation: PresentationRefresh,
    integration: IntegrationRefresh,
}

struct SettingsChange {
    effects: SettingsEffects,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SettingsChangeKind {
    Unchanged,
    Changed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RestartDisposition {
    None,
    Ordinary,
    Onboarding,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ApplicationManagerRefresh {
    None,
    IfApplicationsPageIsOpen,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PresentationRefresh {
    SettingsMaterialOnly,
    FullRuntime,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum IntegrationRefresh {
    StartupSyncOnly { start_with_windows: bool },
    FullRuntime { start_with_windows: bool },
}

pub(super) fn apply_color_outcome(target: ColorTarget, auxiliary: &mut ModuleHost) {
    if let ColorOutcome::Changed = auxiliary.choose_settings_color(target) {
        auxiliary.invalidate_settings();
    }
}

pub(super) fn apply_changed_settings(
    mut next: DockSettings,
    context: &mut SettingsEventContext<'_>,
    mode: SettingsApplyMode,
) -> Result<bool, AppError> {
    let submitted = context.auxiliary.settings_submission();
    next.application_icon_overrides = context
        .auxiliary
        .merge_application_icon_overrides(context.dock_model.settings());
    let Some(settings) = context.dock_model.prepare_settings(next)? else {
        if context.settings_persistence.has_pending_operation() {
            show_settings_persistence_rejection(PersistenceRequestError::Busy, context);
            return Ok(false);
        }
        let settings = context.dock_model.settings().clone();
        let mut change = prepare_settings_change(settings.clone(), &settings, mode);
        complete_submission(Some(&submitted), settings, &mut change.effects, context);
        if mode == SettingsApplyMode::OnboardingRestart {
            context.auxiliary.end_onboarding();
        }
        let restarting = change.effects.restart != RestartDisposition::None;
        apply_committed_settings(change.effects, context)?;
        return Ok(restarting);
    };
    let request = context.settings_persistence.request_save(
        SettingsSaveReason::Apply {
            onboarding: mode == SettingsApplyMode::OnboardingRestart,
            submitted: Box::new(submitted),
        },
        settings,
    );
    match request {
        Ok(()) => Ok(true),
        Err(error) => {
            show_settings_persistence_rejection(error, context);
            Ok(false)
        }
    }
}

pub(super) fn show_settings_persistence_rejection(
    error: PersistenceRequestError,
    context: &SettingsEventContext<'_>,
) {
    lotus_windows::diagnostics::record_message(
        "settings.save_request_rejected",
        error.message(),
    );
    show_error(
        context.auxiliary.settings_owner(),
        "Lotus Settings",
        error.message(),
    );
}

pub(super) fn apply_persisted_settings(
    reason: SettingsSaveReason,
    settings: DockSettings,
    context: &mut SettingsEventContext<'_>,
) -> Result<(), AppError> {
    let initial_setup = match &reason {
        SettingsSaveReason::PreviewSetup {
            generation,
            mode: SetupMode::Required,
            replies,
        } => Some((*generation, replies.clone())),
        _ => None,
    };
    let (mode, submitted) = match reason {
        SettingsSaveReason::Apply {
            onboarding,
            submitted,
        } => {
            let mode = if onboarding {
                SettingsApplyMode::OnboardingRestart
            } else {
                SettingsApplyMode::Ordinary
            };
            (mode, Some(submitted))
        }
        SettingsSaveReason::PreviewSettings { .. }
        | SettingsSaveReason::PreviewSetup { .. } => (SettingsApplyMode::Ordinary, None),
        SettingsSaveReason::Reorder | SettingsSaveReason::Pin => {
            let applications = context.auxiliary.reconcile_application_view(
                context.window_tracker.current_windows(),
                &settings,
                context.window_tracker.window_revision(),
            );
            context.dock_model.commit_persisted_settings(
                settings,
                context.window_tracker.current_windows(),
                applications.clone(),
            )?;
            context.auxiliary.reconcile_switcher_windows(
                context.window_tracker.current_windows(),
                applications,
                context.graphics,
            )?;
            present_dock_change(
                context.primary_dock,
                context.graphics,
                context.auxiliary,
                context.dock_model,
            )?;
            return Ok(());
        }
    };
    let mut change =
        prepare_settings_change(settings.clone(), context.dock_model.settings(), mode);
    let applications = context.auxiliary.reconcile_application_view(
        context.window_tracker.current_windows(),
        &settings,
        context.window_tracker.window_revision(),
    );
    context.dock_model.commit_persisted_settings(
        settings.clone(),
        context.window_tracker.current_windows(),
        applications.clone(),
    )?;
    if let Some((generation, replies)) = initial_setup {
        // A first-run process has no active modules. Start them from the saved
        // settings through the usual startup path in the replacement process.
        return complete_initial_setup(generation, &replies, context);
    }
    complete_submission(submitted.as_deref(), settings, &mut change.effects, context);
    context.auxiliary.reconcile_switcher_windows(
        context.window_tracker.current_windows(),
        applications,
        context.graphics,
    )?;
    if mode == SettingsApplyMode::OnboardingRestart {
        context.auxiliary.end_onboarding();
    }
    apply_committed_settings(change.effects, context)
}

fn complete_submission(
    submitted: Option<&SettingsSubmission>,
    settings: DockSettings,
    effects: &mut SettingsEffects,
    context: &mut SettingsEventContext<'_>,
) {
    let requested = effects.restart;
    let ready = context.auxiliary.complete_settings_save(
        submitted,
        settings,
        requested != RestartDisposition::None,
    );
    effects.restart = if ready {
        match requested {
            RestartDisposition::None => RestartDisposition::Ordinary,
            requested => requested,
        }
    } else {
        if requested != RestartDisposition::None {
            lotus_windows::diagnostics::record_message(
                "settings.restart_deferred",
                "preserved unsaved edits made while settings were being saved",
            );
        }
        RestartDisposition::None
    };
}

pub(super) fn show_settings_persistence_failure(
    outcome: PersistenceOutcome,
    context: &SettingsEventContext<'_>,
) {
    let PersistenceOutcome::Failed(error) = outcome else {
        return;
    };
    lotus_windows::diagnostics::record_message("settings.save_failed", &error);
    show_error(
        context.auxiliary.settings_owner(),
        "Lotus Settings",
        &format!("Lotus could not save your settings.\n\n{error}"),
    );
}

fn prepare_settings_change(
    next: DockSettings,
    current: &DockSettings,
    mode: SettingsApplyMode,
) -> SettingsChange {
    let next = next.retaining_externally_managed(current).normalized();
    let impact = SettingsImpact::between(current, &next);
    let start_with_windows = next.start_with_windows;

    let change = if impact.changed {
        SettingsChangeKind::Changed
    } else {
        SettingsChangeKind::Unchanged
    };

    let mut effects = if impact.changed {
        SettingsEffects {
            change,
            restart: if impact.restart_required {
                RestartDisposition::Ordinary
            } else {
                RestartDisposition::None
            },
            applications: ApplicationManagerRefresh::IfApplicationsPageIsOpen,
            presentation: PresentationRefresh::FullRuntime,
            integration: IntegrationRefresh::FullRuntime { start_with_windows },
        }
    } else {
        SettingsEffects {
            change,
            restart: RestartDisposition::None,
            applications: ApplicationManagerRefresh::None,
            presentation: PresentationRefresh::SettingsMaterialOnly,
            integration: IntegrationRefresh::StartupSyncOnly { start_with_windows },
        }
    };
    if mode == SettingsApplyMode::OnboardingRestart {
        effects.restart = RestartDisposition::Onboarding;
    }

    SettingsChange { effects }
}

fn apply_committed_settings(
    result: SettingsEffects,
    context: &mut SettingsEventContext<'_>,
) -> Result<(), AppError> {
    apply_settings_material(result.presentation, context);

    if result.restart == RestartDisposition::Onboarding {
        return restart_after_onboarding(
            context.auxiliary,
            context.dock_model.settings(),
            context.graphics,
            context.startup_mode,
        );
    }

    synchronize_startup(
        result.integration,
        context.auxiliary.settings_owner(),
        context.startup_registration_allowed,
    );
    if result.change == SettingsChangeKind::Unchanged {
        restart_if_required(
            result.restart,
            context.auxiliary.settings_owner(),
            context.startup_mode,
        );
        return Ok(());
    }

    let runtime_result = apply_runtime_integration(context, result.integration)
        .and_then(|()| apply_runtime_presentation(result.presentation, context));
    finish_runtime_refresh(result.applications, context.auxiliary, context.dock_model);
    if let Err(error) = runtime_result {
        lotus_windows::diagnostics::record_error("settings.runtime_refresh_failed", &error);
        show_error(
            context.auxiliary.settings_owner(),
            "Lotus Settings",
            &format!(
                "Lotus saved your settings but could not fully apply them. Restart Lotus to finish applying the change.\n\n{error}"
            ),
        );
        return Ok(());
    }
    restart_if_required(
        result.restart,
        context.auxiliary.settings_owner(),
        context.startup_mode,
    );
    Ok(())
}

fn restart_after_onboarding(
    auxiliary: &mut ModuleHost,
    settings: &DockSettings,
    graphics: &mut DeviceState,
    startup_mode: StartupMode,
) -> Result<(), AppError> {
    auxiliary.hide_settings();
    if let Err(error) = restart_current_process(startup_mode) {
        auxiliary.open_settings_without_refresh(settings, graphics)?;
        show_restart_error(auxiliary.settings_owner(), &error);
    } else {
        request_exit(0);
    }
    Ok(())
}

fn apply_settings_material(
    presentation: PresentationRefresh,
    context: &mut SettingsEventContext<'_>,
) {
    match presentation {
        PresentationRefresh::SettingsMaterialOnly | PresentationRefresh::FullRuntime => {
            context
                .auxiliary
                .apply_material_to_settings_window(context.dock_model.settings());
        }
    }
}

fn synchronize_startup(
    integration: IntegrationRefresh,
    owner: WindowHandle,
    startup_registration_allowed: bool,
) {
    let start_with_windows = match integration {
        IntegrationRefresh::StartupSyncOnly { start_with_windows }
        | IntegrationRefresh::FullRuntime { start_with_windows } => start_with_windows,
    };

    if startup_registration_allowed
        && let Err(error) = startup_registration::sync(start_with_windows)
    {
        show_error(
            owner,
            "Lotus Settings",
            &format!(
                "Lotus saved your preference but could not update Windows startup.\n\n{error}"
            ),
        );
    }
}

fn apply_runtime_integration(
    context: &mut SettingsEventContext<'_>,
    integration: IntegrationRefresh,
) -> Result<(), AppError> {
    let IntegrationRefresh::FullRuntime { .. } = integration else {
        return Ok(());
    };
    context.auxiliary.reconcile(
        context.primary_dock.window(),
        context.dock_model.settings(),
        true,
        context.startup_mode.allows_shell_integration(),
    )?;
    let _changed = context.auxiliary.refresh_media(context.dock_model);

    Ok(())
}

fn apply_runtime_presentation(
    presentation: PresentationRefresh,
    context: &mut SettingsEventContext<'_>,
) -> Result<(), AppError> {
    if presentation != PresentationRefresh::FullRuntime {
        return Ok(());
    }

    lotus_windows::backdrop::apply_dock_settings(
        context.primary_dock.window().handle(),
        context.dock_model.settings(),
    );
    context.auxiliary.propagate_settings(
        context.dock_model.settings(),
        context.primary_dock.window(),
        context.graphics,
    )?;
    context.auxiliary.prepare_input_presentations(
        context.primary_dock.window(),
        context.dock_model,
        context.graphics,
    );
    present_dock_change(
        context.primary_dock,
        context.graphics,
        context.auxiliary,
        context.dock_model,
    )?;
    if context.startup_mode.allows_shell_integration() {
        apply_fullscreen_visibility(
            context.primary_dock,
            context.window_tracker,
            context.dock_model,
            context.auxiliary,
        )?;
    }

    Ok(())
}

fn finish_runtime_refresh(
    application_manager: ApplicationManagerRefresh,
    auxiliary: &mut ModuleHost,
    dock_model: &DockRuntime,
) {
    auxiliary.clear_icon_caches();
    if application_manager == ApplicationManagerRefresh::IfApplicationsPageIsOpen
        && auxiliary.settings_on_apps_page()
    {
        auxiliary.refresh_application_manager(dock_model.items());
    }
    auxiliary.invalidate_settings();
}

fn restart_if_required(
    restart: RestartDisposition,
    owner: WindowHandle,
    startup_mode: StartupMode,
) {
    if restart == RestartDisposition::Ordinary {
        if let Err(error) = restart_current_process(startup_mode) {
            show_restart_error(owner, &error);
        } else {
            request_exit(0);
        }
    }
}

fn show_restart_error(owner: WindowHandle, error: &RestartError) {
    show_error(
        owner,
        "Lotus Settings",
        &format!("Lotus saved your settings but could not restart.\n\n{error}"),
    );
}

pub(super) fn restart_current_process(mode: StartupMode) -> Result<(), RestartError> {
    let executable = std::env::current_exe()?;
    // Start the known executable directly: a shell extension must not delay the
    // handoff, and the current process exits only after creation succeeds.
    let mut command = std::process::Command::new(executable);
    command.args([
        "--restart-after",
        &std::process::id().to_string(),
        "--open-settings",
        mode.restart_argument(),
    ]);
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    Ok(())
}
