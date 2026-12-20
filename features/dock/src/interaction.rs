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
    insertion_slot: usize,
}

impl DockMove {
    pub fn request(self, items: &[DockItem]) -> Option<DockReorderRequest> {
        let insert_after = self.insertion_slot == items.len();
        let target = self.insertion_slot.checked_sub(usize::from(insert_after))?;
        Some(DockReorderRequest {
            source_id: items.get(self.source)?.id.clone(),
            target_id: items.get(target)?.id.clone(),
            insert_after,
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
        let mut changed = scene.set_hovered(target);
        if scene.drag().is_some() {
            changed |= scene.update_drag(x);
        } else if let Some(candidate) = self.candidate
            && threshold_crossed(candidate, x, y, self.threshold)
        {
            changed |= scene.begin_drag(candidate.source_index, candidate.origin_x);
            changed |= scene.update_drag(x);
        }
        changed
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
            }),
            Some(
                DockHitTarget::Jirachi
                | DockHitTarget::Media(_)
                | DockHitTarget::SystemStatus(_)
                | DockHitTarget::ShowDesktop,
            )
            | None => None,
        };
        scene.set_hovered(target) | scene.set_pressed(target)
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
        let pressed = scene.interaction().pressed;
        let mut changed = scene.set_pressed(None) | scene.set_hovered(released_over);
        self.candidate = None;

        if scene.drag().is_some() {
            scene.update_drag(x);
            let intent = drop_move(scene).map(DockInteractionIntent::Reorder);
            changed |= scene.cancel_drag();
            return DockInteractionOutcome { changed, intent };
        }
        let intent = if pressed == released_over {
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

    // Preserve hidden applications in the model by inserting before the next
    // visible item, or directly after the last visible item at the right edge.
    let destination = placement.destination;
    let slot = destination + usize::from(destination > placement.source);
    let insertion_slot = layout.items[slot..]
        .iter()
        .find(|item| !item.exiting)
        .map_or_else(
            || layout.items[destination].source_index.saturating_add(1),
            |item| item.source_index,
        );
    Some(DockMove {
        source: layout.items[placement.source].source_index,
        insertion_slot,
    })
}

fn threshold_crossed(
    candidate: DragCandidate,
    x: i32,
    y: i32,
    threshold: DragThreshold,
) -> bool {
    candidate.origin_x.abs_diff(x) >= threshold.horizontal
        || candidate.origin_y.abs_diff(y) >= threshold.vertical
}
