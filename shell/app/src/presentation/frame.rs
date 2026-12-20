use lotus_ui::frame::{FramePass, FrameTrigger};
use lotus_windows::graphics::{DeviceState, GraphicsDeviceHealth};

use crate::ShellRuntime;
use crate::error::AppError;
use crate::features::dock::DockRuntime;
use crate::features::dock::primary::PrimaryDock;

pub(crate) fn flush_frame(
    primary_dock: &mut PrimaryDock,
    graphics: &mut DeviceState,
    dock_model: &mut DockRuntime,
    shell: &mut ShellRuntime,
    trigger: FrameTrigger,
) -> Result<bool, AppError> {
    if graphics.health() == GraphicsDeviceHealth::Lost {
        primary_dock.window().set_animation_active(false)?;
        return Ok(false);
    }
    let mut pass = FramePass::new(trigger);
    let result = primary_dock
        .render_in_frame(&mut pass, dock_model)
        .and_then(|()| shell.render_frames(&mut pass));
    if let Err(error) = result {
        if !error.defer_for_graphics_recovery(graphics) {
            return Err(error);
        }
        shell.mark_presentations_unavailable();
        primary_dock.window().set_animation_active(false)?;
        return Ok(false);
    }
    primary_dock
        .window()
        .set_animation_active(pass.animation_active())?;
    crate::presentation::layout::sync_mascot_deadline(primary_dock, dock_model, shell)?;
    Ok(!pass.retry_pending())
}
