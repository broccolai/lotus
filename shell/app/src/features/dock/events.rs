use std::time::Instant;

use lotus_windows::WindowHandle;
use lotus_windows::graphics::{DeviceState, SurfaceSize};
use lotus_windows::system::dialog::show_error;
use lotus_windows::window::{DockEvent, PopupAlignment, SignedPoint};

use crate::ShellRuntime;
use crate::error::AppError;
use crate::features::dock::DockRuntime;
use crate::features::dock::pointer::{Action, DockAction};
use crate::features::dock::primary::PrimaryDock;
use crate::features::status::ZoneAction;
use crate::presentation::layout::present_dock_change;
use crate::presentation::visuals::DockHitTarget;
use crate::settings::persistence::SettingsSaveReason;

pub(crate) fn handle_window_event(
    event: DockEvent,
    primary_dock: &mut PrimaryDock,
    graphics: &mut DeviceState,
    dock_model: &mut DockRuntime,
    shell: &mut ShellRuntime,
) -> Result<(), AppError> {
    match event {
        DockEvent::Resized { width, height } => {
            if let Some(size) = SurfaceSize::new(width, height) {
                primary_dock.resize_surface(graphics, size)?;
            }
        }
        DockEvent::DpiChanged { dpi } => {
            dock_model.set_dpi(dpi)?;
            dock_model.set_drag_threshold(primary_dock.window().surface().drag_threshold());
            present_dock_change(primary_dock, graphics, shell, dock_model)?;
        }
        DockEvent::Wheel { .. }
        | DockEvent::Pointer(_)
        | DockEvent::ContextMenuRequested(_) => {
            let (changed, action) =
                dock_model.resolve_input(event, primary_dock.window().surface());
            if changed {
                primary_dock.invalidate();
            }
            if let Some(action) = action {
                execute_dock_action(action, primary_dock, graphics, dock_model, shell)?;
            }
        }
        DockEvent::AnimationFrame => {
            shell.advance_launcher_animation();
            if dock_model.advance_departure(Instant::now()) {
                primary_dock.resize_for_model(graphics, dock_model)?;
            }
        }
        DockEvent::MascotAnimationDeadline => {
            if dock_model.advance_mascot_animation()
                && primary_dock.window().surface().can_animate()
            {
                primary_dock.invalidate();
            }
        }
        DockEvent::StatusRefreshRequested => {
            if dock_model.refresh_status() {
                primary_dock.invalidate();
            }
            shell.refresh_status();
        }
        DockEvent::RenderRequested => {
            primary_dock.invalidate();
        }
    }
    Ok(())
}

fn apply_reorder(
    movement: lotus_dock::interaction::DockMove,
    owner: WindowHandle,
    dock_model: &mut DockRuntime,
    shell: &ShellRuntime,
) -> bool {
    let Some(reorder) = movement
        .request(dock_model.items())
        .and_then(|request| dock_model.prepare_reorder(&request))
    else {
        return false;
    };
    let mut settings = shell.preferences().clone();
    settings.item_order = reorder.order().to_vec();
    if let Err(error) = shell.persistence.request_save(
        SettingsSaveReason::Reorder,
        lotus_core::settings::PreparedSettings::new(settings),
    ) {
        show_error(owner, "Lotus", error.message());
        return false;
    }
    dock_model.preview_reorder(reorder);
    true
}

fn activate_dock_item(
    source_index: usize,
    anchor: Option<SignedPoint>,
    owner: WindowHandle,
    graphics: &mut DeviceState,
    dock_model: &mut DockRuntime,
    shell: &mut ShellRuntime,
) -> Result<(), AppError> {
    shell.hide_launcher();
    if let Some(anchor) = anchor
        && dock_model
            .item(source_index)
            .is_some_and(|item| item.windows.len() > 1)
    {
        return shell.open_window_picker(anchor, source_index, dock_model, graphics);
    }
    dock_model.activate_item(source_index, owner);
    Ok(())
}

fn open_context_target(
    target: DockHitTarget,
    anchor: SignedPoint,
    alignment: PopupAlignment,
    shift_held: bool,
    graphics: &mut DeviceState,
    dock_model: &DockRuntime,
    shell: &mut ShellRuntime,
) -> Result<(), AppError> {
    match target {
        DockHitTarget::Jirachi => {
            shell.open_context_menu(anchor, alignment, graphics)?;
        }
        DockHitTarget::Item(source_index) => {
            shell.open_application_context_menu(
                anchor,
                source_index,
                shift_held,
                dock_model,
                graphics,
            )?;
        }
        DockHitTarget::Media(_)
        | DockHitTarget::SystemStatus(_)
        | DockHitTarget::ShowDesktop => {}
    }
    Ok(())
}

pub(crate) fn execute_dock_action(
    action: DockAction,
    primary_dock: &mut PrimaryDock,
    graphics: &mut DeviceState,
    dock_model: &mut DockRuntime,
    shell: &mut ShellRuntime,
) -> Result<(), AppError> {
    // Replica events can have been queued against a scene preceding a tracker or settings update.
    if action.revision != dock_model.interaction_revision() {
        return Ok(());
    }
    let owner = action.owner;
    match action.kind {
        Action::Cycle(index, delta) => {
            if dock_model.cycle_windows(index, owner, delta) {
                shell.hide_launcher();
                shell.hide_context_menu();
            }
        }
        Action::HideContextMenu => shell.hide_context_menu(),
        Action::HideLauncher => shell.hide_launcher(),
        Action::Reorder(movement, point) => {
            if apply_reorder(movement, owner, dock_model, shell) {
                primary_dock.invalidate();
                // Replica coordinates never belong to the primary scene.
                if owner == primary_dock.window().handle() {
                    dock_model.pointer_moved(point.x, point.y);
                }
            }
            shell.hide_launcher();
        }
        Action::Activate(target, anchor, shift_held) => match target {
            DockHitTarget::Item(source_index) => activate_dock_item(
                source_index,
                anchor,
                owner,
                graphics,
                dock_model,
                shell,
            )?,
            DockHitTarget::Jirachi => {
                shell.toggle_launcher(
                    primary_dock.window(),
                    dock_model.items(),
                    graphics,
                )?;
            }

            DockHitTarget::Media(target) => {
                shell.hide_launcher();
                shell.activate_zone(
                    ZoneAction::Media(target),
                    owner,
                    dock_model,
                    graphics,
                )?;
            }
            DockHitTarget::SystemStatus(kind) => {
                shell.hide_launcher();
                shell.activate_zone(
                    ZoneAction::Status(kind, shift_held),
                    owner,
                    dock_model,
                    graphics,
                )?;
            }
            DockHitTarget::ShowDesktop => {
                shell.hide_launcher();
                shell.toggle_desktop();
            }
        },
        Action::Context {
            target,
            anchor,
            alignment,
            shift_held,
        } => {
            shell.hide_launcher();
            open_context_target(
                target, anchor, alignment, shift_held, graphics, dock_model, shell,
            )?;
        }
    }
    Ok(())
}
