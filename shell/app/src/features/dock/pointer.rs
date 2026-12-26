use std::time::Instant;

use lotus_dock::interaction::{
    DockInteraction, DockInteractionIntent, DockInteractionOutcome, DockMove,
};
use lotus_windows::WindowHandle;
use lotus_windows::diagnostics::responsiveness::{LayoutOperation, METRICS};
use lotus_windows::window::{
    DockContextRequest, DockEvent, DockSurface, PointerEvent, PopupAlignment, SignedPoint,
};

use crate::presentation::visuals::{DockAnchor, DockHitTarget, DockScene};

#[derive(Clone, Copy)]
pub(crate) struct DockAction {
    pub(crate) revision: u64,
    pub(crate) owner: WindowHandle,
    pub(crate) kind: Action,
}

#[derive(Clone, Copy)]
pub(crate) enum Action {
    HideContextMenu,
    HideLauncher,
    Reorder(DockMove, SignedPoint),
    Cycle(usize, i32),
    Activate(DockHitTarget, Option<SignedPoint>, bool),
    Context {
        target: DockHitTarget,
        anchor: SignedPoint,
        alignment: PopupAlignment,
        shift_held: bool,
    },
}

pub(crate) enum DockSource {
    Primary,
    Replica,
}

impl DockSource {
    // Hit testing and popup placement must both use the originating scene.
    pub(crate) fn resolve(
        self,
        event: DockEvent,
        scene: &mut DockScene,
        interaction: &mut DockInteraction,
        surface: &DockSurface,
        revision: u64,
    ) -> (bool, Option<DockAction>) {
        let (hit, popup) = match self {
            Self::Primary => (LayoutOperation::DockHitTest, LayoutOperation::DockPopup),
            Self::Replica => (
                LayoutOperation::MonitorHitTest,
                LayoutOperation::MonitorPopup,
            ),
        };
        let owner = surface.handle();
        let action = |kind| {
            Some(DockAction {
                revision,
                owner,
                kind,
            })
        };
        match event {
            DockEvent::Wheel { x, y, delta } => {
                if delta == 0
                    || scene.drag().is_some()
                    || scene.interaction().pressed.is_some()
                {
                    return (false, None);
                }
                let Some(DockHitTarget::Item(index)) = hit_test(scene, x, y, hit) else {
                    return (false, None);
                };
                (false, action(Action::Cycle(index, delta)))
            }
            DockEvent::ContextMenuRequested(request) => {
                let DockContextRequest::Pointer {
                    screen,
                    client,
                    shift_held,
                } = request
                else {
                    return (false, None);
                };
                let Some((target, anchor, alignment)) =
                    popup_target_anchor(scene, owner, screen, client, popup)
                else {
                    return (false, None);
                };
                (
                    interaction.cancel(scene),
                    action(Action::Context {
                        target,
                        anchor,
                        alignment,
                        shift_held,
                    }),
                )
            }
            DockEvent::Pointer(pointer) => {
                let outcome = dock_event(scene, interaction, pointer, hit);
                let kind = match pointer {
                    PointerEvent::LeftButtonPressed { .. } => Action::HideContextMenu,
                    PointerEvent::LeftButtonReleased { x, y, shift_held } => {
                        release_action(
                            shift_held,
                            outcome.intent.as_ref(),
                            SignedPoint { x, y },
                            scene,
                            surface,
                            popup,
                        )
                    }
                    _ => return (outcome.changed, None),
                };
                (outcome.changed, action(kind))
            }
            _ => (false, None),
        }
    }
}

fn release_action(
    shift_held: bool,
    intent: Option<&DockInteractionIntent>,
    client: SignedPoint,
    scene: &DockScene,
    surface: &DockSurface,
    operation: LayoutOperation,
) -> Action {
    match intent {
        Some(DockInteractionIntent::Reorder(movement)) => {
            Action::Reorder(*movement, client)
        }
        Some(DockInteractionIntent::Activate(target @ DockHitTarget::Item(_))) => {
            let anchor = surface.client_to_screen(client).ok().and_then(|screen| {
                popup_target_anchor(scene, surface.handle(), screen, client, operation)
                    .map(|(_, anchor, _)| anchor)
            });
            Action::Activate(*target, anchor, shift_held)
        }
        Some(DockInteractionIntent::Activate(target)) => {
            Action::Activate(*target, None, shift_held)
        }
        None => Action::HideLauncher,
    }
}

pub(crate) fn hit_test(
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

fn dock_event(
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
        PointerEvent::LeftButtonReleased { x, y, .. } => {
            let had_drag = scene.drag().is_some();
            let started = Instant::now();
            let target = hit_test(scene, x, y, operation);
            let outcome = interaction.pointer_released(scene, target, x, y);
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
pub(crate) fn button_event(
    scene: &mut DockScene,
    event: PointerEvent,
    operation: LayoutOperation,
) -> (Option<(DockHitTarget, bool)>, bool) {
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
        PointerEvent::LeftButtonReleased { x, y, shift_held } => {
            let pressed = scene.interaction().pressed;
            let action = pressed
                .filter(|target| Some(*target) == hit_test(scene, x, y, operation))
                .map(|target| (target, shift_held));
            (action, scene.set_pressed(None))
        }
        PointerEvent::Cancelled => (None, scene.set_pressed(None)),
    }
}

fn popup_target_anchor(
    scene: &DockScene,
    owner: WindowHandle,
    screen: SignedPoint,
    client: SignedPoint,
    operation: LayoutOperation,
) -> Option<(DockHitTarget, SignedPoint, PopupAlignment)> {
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
