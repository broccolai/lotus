use lotus_core::dock::DockItem;
use lotus_core::window::WindowInfo;

use crate::model::DockReorderRequest;
use crate::scene::{DockHitTarget, DockScene};

#[derive(Debug)]
pub struct DockInteractionOutcome {
    pub changed: bool,
    pub intent: Option<DockInteractionIntent>,
}

#[derive(Debug)]
pub enum DockInteractionIntent {
    Activate(DockHitTarget),
    Reorder(DockMove),
}

#[derive(Clone, Copy, Debug)]
pub struct DockMove {
    source: usize,
    target: usize,
    insert_after: bool,
}

impl DockMove {
    pub fn request(self, items: &[DockItem]) -> Option<DockReorderRequest> {
        Some(DockReorderRequest {
            source_id: items.get(self.source)?.id.clone(),
            target_id: items.get(self.target)?.id.clone(),
            insert_after: self.insert_after,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DragThreshold {
    horizontal: u32,
    vertical: u32,
}

impl From<(u32, u32)> for DragThreshold {
    fn from((horizontal, vertical): (u32, u32)) -> Self {
        Self {
            horizontal: horizontal.max(1),
            vertical: vertical.max(1),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DragCandidate {
    source_index: usize,
    origin_x: i32,
    origin_y: i32,
    crossed_vertical: bool,
}

pub struct DockInteraction {
    threshold: DragThreshold,
    candidate: Option<DragCandidate>,
}

impl DockInteraction {
    pub fn new(threshold: (u32, u32)) -> Self {
        Self {
            threshold: threshold.into(),
            candidate: None,
        }
    }

    pub fn set_drag_threshold(&mut self, threshold: (u32, u32)) {
        self.threshold = threshold.into();
    }

    /// Cancel indexed input when an application, launch or tracked window changes.
    /// Presentation-only updates keep a held click or drag intact.
    pub fn reconcile_sources<Asset: Clone>(
        &mut self,
        scene: &mut DockScene<Asset>,
        previous: &[DockItem],
        current: &[DockItem],
    ) -> bool {
        let unchanged = previous.len() == current.len()
            && previous.iter().zip(current).all(|(previous, current)| {
                previous.id.eq_ignore_ascii_case(&current.id)
                    && previous.application_key == current.application_key
                    && previous.launch == current.launch
                    // A recycled HWND can belong to a different window of the same app.
                    && previous.windows.iter().map(WindowInfo::key)
                        .eq(current.windows.iter().map(WindowInfo::key))
            });
        if unchanged {
            return false;
        }
        self.cancel(scene);
        true
    }

    pub fn pointer_moved<Asset: Clone>(
        &mut self,
        scene: &mut DockScene<Asset>,
        target: Option<DockHitTarget>,
        x: i32,
        y: i32,
    ) -> bool {
        if let Some(candidate) = &mut self.candidate {
            // A vertical excursion disarms the click without lifting the icon.
            candidate.crossed_vertical |=
                candidate.origin_y.abs_diff(y) >= self.threshold.vertical;
        }
        self.track_drag(scene, x) | scene.set_hovered(target)
    }

    fn track_drag<Asset: Clone>(&mut self, scene: &mut DockScene<Asset>, x: i32) -> bool {
        let pressed = scene.interaction().pressed;
        if let Some(drag) = scene.drag() {
            return if pressed == Some(DockHitTarget::Item(drag.source_index)) {
                scene.update_drag(x)
            } else {
                self.cancel(scene)
            };
        }
        let Some(candidate) = self.candidate else {
            return false;
        };
        // A geometry refresh can invalidate the press independently of the model.
        if pressed != Some(DockHitTarget::Item(candidate.source_index)) {
            return self.cancel(scene);
        }
        if candidate.origin_x.abs_diff(x) < self.threshold.horizontal {
            return false;
        }
        self.candidate = None;
        if !scene.begin_drag(candidate.source_index, candidate.origin_x) {
            return self.cancel(scene);
        }
        scene.update_drag(x);
        true
    }

    pub fn pointer_pressed<Asset: Clone>(
        &mut self,
        scene: &mut DockScene<Asset>,
        target: Option<DockHitTarget>,
        x: i32,
        y: i32,
    ) -> bool {
        self.candidate = match target {
            Some(DockHitTarget::Item(source_index)) => Some(DragCandidate {
                source_index,
                origin_x: x,
                origin_y: y,
                crossed_vertical: false,
            }),
            Some(
                DockHitTarget::Jirachi
                | DockHitTarget::Media(_)
                | DockHitTarget::SystemStatus(_)
                | DockHitTarget::ShowDesktop,
            )
            | None => None,
        };
        scene.cancel_drag() | scene.set_hovered(target) | scene.set_pressed(target)
    }

    pub fn release(&mut self) {
        self.candidate = None;
    }

    pub fn cancel<Asset: Clone>(&mut self, scene: &mut DockScene<Asset>) -> bool {
        self.candidate = None;
        scene.cancel_drag() | scene.set_pressed(None) | scene.set_hovered(None)
    }

    pub fn pointer_released<Asset: Clone>(
        &mut self,
        scene: &mut DockScene<Asset>,
        released_over: Option<DockHitTarget>,
        x: i32,
    ) -> DockInteractionOutcome {
        // Capture can deliver button-up outside the dock, or before a move
        // reaches us. Use that final x with the same placement as the preview.
        let mut changed = self.track_drag(scene, x);
        let pressed = scene.interaction().pressed;
        changed |= scene.set_pressed(None) | scene.set_hovered(released_over);
        let candidate = self.candidate.take();

        if scene.drag().is_some() {
            let intent = drop_move(scene).map(DockInteractionIntent::Reorder);
            changed |= scene.cancel_drag();
            return DockInteractionOutcome { changed, intent };
        }
        let click = !matches!(pressed, Some(DockHitTarget::Item(_)))
            || candidate.is_some_and(|press| !press.crossed_vertical);
        let intent = if click && pressed == released_over {
            pressed.map(DockInteractionIntent::Activate)
        } else {
            None
        };
        DockInteractionOutcome { changed, intent }
    }
}

fn drop_move<Asset: Clone>(scene: &DockScene<Asset>) -> Option<DockMove> {
    let size = scene.desired_size();
    let layout = scene.layout(size.width(), size.height());
    let placement = scene.drag()?.placement(&layout.items)?;
    if placement.source == placement.destination {
        return None;
    }

    // Anchor to the visible app we crossed. An adjacent model index can
    // belong to a hidden app, and the saved order can include closed apps.
    Some(DockMove {
        source: layout.items[placement.source].source_index,
        target: layout.items[placement.destination].source_index,
        insert_after: placement.destination > placement.source,
    })
}
