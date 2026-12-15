use lotus_core::settings::DockSettings;
use lotus_dock::model::SettingsImpact;
use lotus_settings_protocol::SetupMode;
use lotus_windows::dialog::show_error;
use lotus_windows::interaction::request_exit;
use lotus_windows::startup::StartupMode;
use lotus_windows::{WindowHandle, startup as startup_registration};

use super::presentation::{apply_fullscreen_visibility, present_dock_change};
use super::settings_events::SettingsEventContext;
use crate::app::settings_persistence::SettingsSaveReason;
use crate::app::{AppError, RestartError};

pub(super) fn apply_persisted_settings(
    reason: &SettingsSaveReason,
    settings: DockSettings,
    context: &mut SettingsEventContext<'_>,
) -> Result<(), AppError> {
    if matches!(reason, SettingsSaveReason::Reorder) {
        context.dock_model.confirm_reorder();
        return Ok(());
    }

    let impact = SettingsImpact::between(context.dock_model.settings(), &settings);
    let start_with_windows = settings.start_with_windows;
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

    if matches!(
        reason,
        SettingsSaveReason::Setup {
            mode: SetupMode::Required,
            ..
        }
    ) {
        // First-run modules start in the replacement process after setup is acknowledged.
        return Ok(());
    }
    context.auxiliary.reconcile_switcher_windows(
        context.window_tracker.current_windows(),
        applications,
        context.graphics,
    )?;

    if matches!(reason, SettingsSaveReason::Pin) {
        return present_dock_change(
            context.primary_dock,
            context.graphics,
            context.auxiliary,
            context.dock_model,
        );
    }
    synchronize_startup(
        start_with_windows,
        context.auxiliary.settings_owner(),
        context.startup_registration_allowed,
    );
    if !impact.changed {
        return Ok(());
    }
    let runtime_result = apply_runtime_integration(context)
        .and_then(|()| apply_runtime_presentation(context));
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

    if impact.restart_required {
        let owner = context.auxiliary.settings_owner();
        let startup_mode = context.startup_mode;
        if let Err(error) = restart_current_process(startup_mode) {
            show_restart_error(owner, &error);
        }
    }
    Ok(())
}
fn synchronize_startup(
    start_with_windows: bool,
    owner: WindowHandle,
    startup_registration_allowed: bool,
) {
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
) -> Result<(), AppError> {
    context
        .auxiliary
        .reconcile(context.primary_dock.window(), context.dock_model.settings())?;
    let _changed = context.auxiliary.refresh_media(context.dock_model);

    Ok(())
}

fn apply_runtime_presentation(
    context: &mut SettingsEventContext<'_>,
) -> Result<(), AppError> {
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
    if context.integration.shell_effects_allowed() {
        apply_fullscreen_visibility(
            context.primary_dock,
            context.window_tracker,
            context.dock_model,
            context.auxiliary,
        )?;
    }

    Ok(())
}

fn show_restart_error(owner: WindowHandle, error: &RestartError) {
    show_error(
        owner,
        "Lotus Settings",
        &format!("Lotus saved your settings but could not restart.\n\n{error}"),
    );
}

pub(super) fn restart_current_process(mode: StartupMode) -> Result<(), RestartError> {
    if mode == StartupMode::StandaloneShell
        && let Some(parent) = lotus_windows::desktop::host::Supervisor::inherited()
    {
        // The parent closes this dock only after it has accepted the restart.
        parent.request_restart()?;
        return Ok(());
    }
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
    request_exit(0);
    Ok(())
}
