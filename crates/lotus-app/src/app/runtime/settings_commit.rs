use std::rc::Rc;

use lotus_core::settings::{DockSettings, SettingsChanges};
use lotus_windows::dialog::show_error;

use super::presentation::{apply_fullscreen_visibility, present_dock_change};
use super::settings_events::SettingsEventContext;
use crate::app::AppError;
use crate::app::settings_persistence::SettingsSaveReason;

/// Disk has committed. A presentation failure must never turn this into a
/// failed save or roll back the user's preferences.
pub(super) fn apply_persisted_settings(
    reason: &SettingsSaveReason,
    settings: DockSettings,
    context: &mut SettingsEventContext<'_>,
) -> bool {
    let changes = SettingsChanges::between(context.shell.preferences(), &settings);
    let applied = context.shell.publish_preferences(settings);
    let result = if matches!(reason, SettingsSaveReason::Reorder) {
        context.dock_model.confirm_reorder(applied);
        context.shell.refresh_launcher_catalog(
            context.primary_dock.window(),
            context.dock_model,
            context.graphics,
        )
    } else {
        refresh_settings(context, applied, changes)
    };
    match result {
        Ok(needs_frame) => needs_frame,
        Err(error) => {
            lotus_windows::diagnostics::record_error(
                "settings.runtime_refresh_failed",
                &error,
            );
            error.mark_graphics_lost(context.graphics);
            show_error(
                context.shell.settings_owner(),
                "Lotus Settings",
                &format!(
                    "Lotus saved your settings but could not fully apply them. Restart Lotus to finish applying the change.\n\n{error}"
                ),
            );
            true
        }
    }
}

fn refresh_settings(
    context: &mut SettingsEventContext<'_>,
    applied: Rc<DockSettings>,
    changes: SettingsChanges,
) -> Result<bool, AppError> {
    let applications = if changes.pins {
        context
            .shell
            .reconcile_application_view(context.window_tracker)
    } else {
        context.shell.application_view()
    };
    let windows = context.window_tracker.current_windows();
    context
        .dock_model
        .apply_settings(applied, changes, windows, applications.clone())?;
    if changes == SettingsChanges::default() {
        return Ok(false);
    }

    let dock = context.primary_dock.window();
    if changes.lifecycle {
        context.shell.reconcile(dock)?;
    }
    let media_changed = changes.media && context.shell.refresh_media(context.dock_model);
    if changes.appearance {
        lotus_windows::backdrop::apply_dock_settings(
            dock.handle(),
            context.shell.preferences(),
        );
    }
    context
        .shell
        .propagate_settings(changes, dock, context.graphics)?;
    if changes.pins {
        context.shell.reconcile_switcher_windows(
            windows,
            applications,
            context.graphics,
        )?;
    }
    if changes.catalog {
        context.shell.refresh_launcher_catalog(
            dock,
            context.dock_model,
            context.graphics,
        )?;
    }
    if changes.picker {
        context
            .shell
            .reconcile_visible_window_picker(context.dock_model, context.graphics)?;
    }
    if changes.input {
        context.shell.prepare_input_presentations(
            dock,
            context.dock_model.items(),
            context.graphics,
        );
    }
    if changes.scene || changes.items || media_changed {
        present_dock_change(
            context.primary_dock,
            context.graphics,
            context.shell,
            context.dock_model,
        )?;
    } else if changes.dock() {
        context.primary_dock.invalidate();
    }
    if changes.scene && context.integration.shell_effects_allowed() {
        apply_fullscreen_visibility(
            context.primary_dock,
            context.dock_model,
            context.window_tracker,
            context.shell,
        )?;
    }
    Ok(true)
}
