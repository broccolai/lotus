use std::time::{Duration, Instant};

use lotus_core::dock::DockItem;
use lotus_core::window::{TrackedWindowKey, WindowInfo};
use lotus_dock::popup::order_picker_windows;
use lotus_windows::WindowHandle;

const WHEEL_DELTA: i32 = 120;
const GESTURE_GAP: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct WindowCycle {
    owner: Option<WindowHandle>,
    group: String,
    order: Vec<TrackedWindowKey>,
    pending: Option<TrackedWindowKey>,
    remainder: i32,
    last_input: Option<Instant>,
}

impl WindowCycle {
    pub(super) fn target(
        &mut self,
        owner: WindowHandle,
        item: &DockItem,
        recent: &[TrackedWindowKey],
        foreground: impl FnOnce() -> Option<TrackedWindowKey>,
        delta: i32,
        now: Instant,
    ) -> Option<TrackedWindowKey> {
        let changed = self.owner != Some(owner)
            || self.group != item.id
            || self.order.len() != item.windows.len()
            || !item.windows.iter().all(|w| self.order.contains(&w.key()));
        let expired = self
            .last_input
            .is_none_or(|last| now.duration_since(last) > GESTURE_GAP);
        if changed || expired {
            self.pending = None;
            self.remainder = 0;
        }
        self.last_input = Some(now);

        let total = self.remainder.saturating_add(delta);
        self.remainder = total % WHEEL_DELTA;
        let steps = total / WHEEL_DELTA;
        if !changed && !expired && steps == 0 {
            return None;
        }

        // Freeze the picker's initial order. Each successful switch updates recency,
        // so re-sorting on every notch would bounce between the first two windows.
        let active = foreground();
        if changed || (expired && active.is_none()) {
            self.owner = Some(owner);
            self.group.clone_from(&item.id);
            self.order = order_picker_windows(&item.windows, active, recent)
                .iter()
                .map(WindowInfo::key)
                .collect();
        }
        if steps == 0 || self.order.len() < 2 {
            return None;
        }

        // Down advances, up goes back. From outside the group, enter at the
        // corresponding end. Coalesced notches issue only one focus request.
        let count = i64::try_from(self.order.len()).ok()?;
        let current = self.pending.or(active);
        let start = current
            .and_then(|key| self.order.iter().position(|&member| member == key))
            .and_then(|index| i64::try_from(index).ok())
            .unwrap_or(if steps < 0 {
                -1
            } else {
                0
            });
        let index = (start - i64::from(steps)).rem_euclid(count);
        let key = *self.order.get(usize::try_from(index).ok()?)?;
        if current == Some(key) {
            // A whole revolution must not interrupt an outstanding restore.
            return None;
        }
        self.pending = None;
        Some(key)
    }

    pub(super) fn requested(&mut self, key: TrackedWindowKey) {
        // Restore may finish after the next wheel message. This is a cursor only,
        // never evidence for the picker's activation history.
        self.pending = Some(key);
    }
}
