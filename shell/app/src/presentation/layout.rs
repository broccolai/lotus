use lotus_windows::applications::window_tracker::{FullscreenDisplay, WindowTracker};
use lotus_windows::graphics::{DeviceState, SurfaceError, SurfaceSize};

use crate::ShellRuntime;
use crate::error::AppError;
use crate::features::dock::DockRuntime;
use crate::features::dock::primary::PrimaryDock;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MonitorPresentationKey {
    tracker: u64,
    dock: u64,
    topology: u64,
    launcher_visible: bool,
}

pub(crate) fn monitor_presentation_key(
    window_tracker: &WindowTracker,
    dock_model: &DockRuntime,
    shell: &ShellRuntime,
) -> MonitorPresentationKey {
    MonitorPresentationKey {
        tracker: window_tracker.presentation_revision(),
        dock: dock_model.revision(),
        topology: shell.monitor_topology_generation(),
        launcher_visible: shell.launcher_is_visible(),
    }
}

pub(crate) fn sync_monitor_presentation(
    primary_dock: &mut PrimaryDock,
    graphics: &mut DeviceState,
    window_tracker: &WindowTracker,
    dock_model: &mut DockRuntime,
    shell: &mut ShellRuntime,
) -> Result<(), AppError> {
    shell.sync_monitor_docks(
        primary_dock.window(),
        dock_model,
        graphics,
        window_tracker,
    )?;
    if shell.session.profile.integrates_shell() {
        apply_fullscreen_visibility(primary_dock, dock_model, window_tracker, shell)?;
    } else {
        primary_dock.window().set_fullscreen_occluded(false)?;
        shell.set_status_fullscreen_occluded(false)?;
    }
    sync_frame_deadline(primary_dock, dock_model, shell)
}

pub(super) fn sync_frame_deadline(
    primary_dock: &PrimaryDock,
    dock_model: &mut DockRuntime,
    shell: &ShellRuntime,
) -> Result<(), AppError> {
    let visible =
        primary_dock.window().surface().can_animate() || shell.has_visible_monitor_dock();
    // Share the dock's one-shot wake. An early wake never advances the mascot,
    // and every drained deadline requests a frame even on an idle desktop.
    let deadline = dock_model
        .mascot_animation_deadline(visible)
        .into_iter()
        .chain(shell.surface_trim_deadline())
        .min();
    primary_dock
        .window()
        .set_mascot_animation_deadline(deadline)?;
    Ok(())
}

pub(crate) fn apply_fullscreen_visibility(
    primary_dock: &mut PrimaryDock,
    dock_model: &mut DockRuntime,
    tracker: &WindowTracker,
    shell: &mut ShellRuntime,
) -> Result<(), AppError> {
    let fullscreen_present = tracker
        .fullscreen_display()
        .is_some_and(FullscreenDisplay::primary);
    let temporarily_revealed = shell.launcher_is_visible();
    let occluded = shell.preferences().hide_when_fullscreen
        && fullscreen_present
        && !temporarily_revealed;
    if occluded {
        shell.hide_launcher();
        primary_dock.stop_animation();
    }
    let changed = primary_dock.window().set_fullscreen_occluded(occluded)?;
    if changed {
        primary_dock.window().discard_pending_input();
        dock_model.cancel_pointer();
        primary_dock.invalidate();
        lotus_windows::diagnostics::record_state(
            "dock.visibility",
            &[
                ("occluded", u64::from(occluded)),
                ("fullscreen_present", u64::from(fullscreen_present)),
                ("search_reveal", u64::from(temporarily_revealed)),
                (
                    "dock_visible",
                    u64::from(primary_dock.window().is_visible()),
                ),
            ],
        );
    }
    shell.set_status_fullscreen_occluded(occluded)?;
    Ok(())
}

pub(crate) fn resize_surface(
    graphics: &mut DeviceState,
    surface: &mut lotus_windows::graphics::CompositionSurfaceState,
    size: SurfaceSize,
) -> Result<(), AppError> {
    match surface.resize(size) {
        Ok(()) => Ok(()),
        Err(SurfaceError::DeviceLost(loss)) => {
            graphics.mark_lost(loss);
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn present_dock_change(
    primary_dock: &mut PrimaryDock,
    graphics: &mut DeviceState,
    host: &mut ShellRuntime,
    model: &mut DockRuntime,
) -> Result<(), AppError> {
    primary_dock.resize_for_model(graphics, model)?;
    host.sync_status(primary_dock.window(), model, graphics)?;
    primary_dock.invalidate();
    Ok(())
}
