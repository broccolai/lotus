use std::time::Instant;

use lotus_dock::interaction::{DockInteraction, DockInteractionOutcome};
use lotus_windows::WindowHandle;
use lotus_windows::responsiveness::{LayoutOperation, METRICS};
use lotus_windows::window::{
    DockContextRequest, PointerEvent, PopupAlignment, SignedPoint,
};

use crate::app::visuals::{DockAnchor, DockHitTarget, DockScene};

pub(in crate::app) fn hit_test(
    scene: &DockScene,
    x: i32,
    y: i32,
    operation: LayoutOperation,
) -> Option<DockHitTarget> {
    let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
    let started = Instant::now();
    let target = scene.hit_test(x, y);
    METRICS.record_layout(operation, started.elapsed());
    target
}

pub(in crate::app) fn dock_event(
    scene: &mut DockScene,
    interaction: &mut DockInteraction,
    event: PointerEvent,
    operation: LayoutOperation,
) -> DockInteractionOutcome {
    let changed = match event {
        PointerEvent::Moved { x, y } => {
            let target = hit_test(scene, x, y, operation);
            interaction.pointer_moved(scene, target, x, y)
        }
        PointerEvent::Left => scene.set_hovered(None),
        PointerEvent::LeftButtonPressed { x, y } => {
            let target = hit_test(scene, x, y, operation);
            interaction.pointer_pressed(scene, target, x, y)
        }
        PointerEvent::LeftButtonReleased { x, y } => {
            let had_drag = scene.drag().is_some();
            let started = Instant::now();
            let target = hit_test(scene, x, y, operation);
            let outcome = interaction.pointer_released(scene, target, x);
            if had_drag {
                METRICS.record_layout(LayoutOperation::DockDrag, started.elapsed());
            }
            return outcome;
        }
        PointerEvent::Cancelled => interaction.cancel(scene),
    };
    DockInteractionOutcome {
        changed,
        intent: None,
    }
}

// Standalone status strips only handle clicks.
pub(in crate::app) fn button_event(
    scene: &mut DockScene,
    event: PointerEvent,
    operation: LayoutOperation,
) -> (Option<(DockHitTarget, SignedPoint)>, bool) {
    match event {
        PointerEvent::Moved { x, y } => {
            let target = hit_test(scene, x, y, operation);
            (None, scene.set_hovered(target))
        }
        PointerEvent::Left => (None, scene.set_hovered(None)),
        PointerEvent::LeftButtonPressed { x, y } => {
            let target = hit_test(scene, x, y, operation);
            (None, scene.set_pressed(target))
        }
        PointerEvent::LeftButtonReleased { x, y } => {
            let pressed = scene.interaction().pressed;
            let action = pressed
                .filter(|target| Some(*target) == hit_test(scene, x, y, operation))
                .map(|target| (target, SignedPoint { x, y }));
            (action, scene.set_pressed(None))
        }
        PointerEvent::Cancelled => (None, scene.set_pressed(None)),
    }
}

pub(in crate::app) fn popup_target_anchor(
    scene: &DockScene,
    owner: WindowHandle,
    request: DockContextRequest,
    operation: LayoutOperation,
) -> Option<(DockHitTarget, SignedPoint, PopupAlignment)> {
    let DockContextRequest::Pointer { screen, client, .. } = request else {
        return None;
    };
    let started = Instant::now();
    let hit =
        scene.popup_target(u32::try_from(client.x).ok()?, u32::try_from(client.y).ok()?);
    METRICS.record_layout(operation, started.elapsed());
    let (target, center) = hit?;
    let (x, alignment) = match (target, scene.anchor()) {
        (DockHitTarget::Jirachi, DockAnchor::Left) => (0, PopupAlignment::Start),
        (DockHitTarget::Jirachi, DockAnchor::Right) => {
            (scene.desired_size().width(), PopupAlignment::End)
        }
        _ => (center, PopupAlignment::Center),
    };
    Some((
        target,
        SignedPoint {
            x: screen
                .x
                .saturating_sub(client.x)
                .saturating_add(i32::try_from(x).ok()?),
            y: owner.dock_popup_y(screen.y.saturating_sub(client.y), scene.dpi()),
        },
        alignment,
    ))
}
