use lotus_core::window::TrackedWindowKey;
use lotus_ui::geometry::{PhysicalRect, PhysicalUnsignedPoint};
use lotus_windows::applications::preview_move::ThumbnailDrag;
use lotus_windows::window::{ContextMenuEvent, SignedPoint};

use super::{ContextMenuEventOutcome, ContextMenuRuntime, ContextMenuScene, PopupAction};

#[derive(Default)]
pub(super) struct PreviewMove {
    press: Option<Press>,
    discard_release: bool,
}

struct Press {
    key: TrackedWindowKey,
    bounds: PhysicalRect,
    drag: ThumbnailDrag,
}

impl PreviewMove {
    pub(super) fn cancel(&mut self) {
        if let Some(press) = self.press.take() {
            // Button-up may already have been drained before capture was released.
            self.discard_release = true;
            press.drag.cancel();
        }
    }

    pub(super) fn reconcile(&mut self, scene: &ContextMenuScene) {
        if let Some(press) = &self.press
            && (!press.drag.popup_unchanged()
                || !scene.picker_previews().contains(&(press.key, press.bounds)))
        {
            self.cancel();
        }
    }
}

impl ContextMenuRuntime {
    pub(crate) fn preview_move_active(&self) -> bool {
        self.preview_move.press.is_some()
    }

    pub(super) fn handle_preview_move(
        &mut self,
        event: ContextMenuEvent,
    ) -> Option<ContextMenuEventOutcome> {
        match event {
            ContextMenuEvent::PointerPressed { x, y, secondary } => {
                self.preview_move.cancel();
                if secondary {
                    return None;
                }
                self.preview_move.discard_release = false;
                if self.surface.resizing() {
                    return None;
                }
                self.picker_identity()?;
                let point =
                    PhysicalUnsignedPoint::new(x.try_into().ok()?, y.try_into().ok()?);
                let (key, bounds) = self
                    .scene
                    .picker_previews()
                    .into_iter()
                    .find(|(_, rect)| rect.contains(point))?;
                if self.scene.pointer_action(x, y) != Some(PopupAction::Activate(key)) {
                    return None;
                }
                self.preview_move.press = Some(Press {
                    key,
                    bounds,
                    drag: ThumbnailDrag::begin(self.handle(), key, SignedPoint { x, y }),
                });
                None
            }
            ContextMenuEvent::PointerMoved { x, y } => {
                let press = self.preview_move.press.as_mut()?;
                press.drag.update(SignedPoint { x, y });
                Some(ContextMenuEventOutcome::None)
            }
            ContextMenuEvent::PointerReleased { x, y, screen } => {
                if std::mem::take(&mut self.preview_move.discard_release) {
                    return Some(ContextMenuEventOutcome::None);
                }
                let press = self.preview_move.press.take()?;
                if !press.drag.is_drag(SignedPoint { x, y }) {
                    return Some(match self.scene.pointer_action(x, y) {
                        Some(PopupAction::Activate(key)) if key == press.key => {
                            self.invoke_action(PopupAction::Activate(key))
                        }
                        _ => ContextMenuEventOutcome::None,
                    });
                }
                if let Some(screen) = screen
                    && press.drag.commit(screen)
                {
                    self.hide();
                }
                Some(ContextMenuEventOutcome::None)
            }
            ContextMenuEvent::DpiChanged { .. }
            | ContextMenuEvent::ContextRequested(_)
            | ContextMenuEvent::Scroll(_)
            | ContextMenuEvent::MoveSelection(_)
            | ContextMenuEvent::SelectionRequested => {
                self.preview_move.cancel();
                None
            }
            // Leaving the popup is expected under capture. An accepted dismissal
            // (including Escape or capture loss) cancels through hide().
            _ => None,
        }
    }
}
