//! A placement belongs to one tracker lifetime. Windows can relocate an app
//! before Lotus sees the topology change, with no indication of who moved it.
//! Only a per-window user command may request a move.
use std::collections::BTreeMap;

use lotus_core::window::{TrackedWindowKey, WindowId};
use lotus_windows::applications::activation::foreground_window;
use lotus_windows::applications::placement::{Placement, Workspaces};
use lotus_windows::applications::window_tracker::WindowTracker;

struct Record {
    current: Placement,
    original: Option<Placement>,
}

impl Record {
    fn observe(previous: Option<Self>, current: Placement, screens: &Workspaces) -> Self {
        let original = previous.and_then(|previous| {
            if let Some(original) = previous.original {
                // Never rebase a pending restore on a subsequent move or resize.
                previous
                    .current
                    .unchanged_on_display(&current)
                    .then_some(original)
            } else {
                (!screens.includes(&previous.current)).then_some(previous.current)
            }
        });
        Self { current, original }
    }
}

#[derive(Default)]
pub(crate) struct WindowPlacements {
    revisions: Option<(u64, u64, u64)>,
    screens: Option<Workspaces>,
    foreground: Option<WindowId>,
    // Remember failed observations too, so title churn never triggers native probes.
    records: BTreeMap<TrackedWindowKey, Option<Record>>,
}

impl WindowPlacements {
    pub(crate) const fn new() -> Self {
        Self {
            revisions: None,
            screens: None,
            foreground: None,
            records: BTreeMap::new(),
        }
    }

    pub(crate) fn sync(&mut self, tracker: &WindowTracker, topology: u64) {
        let revisions = (
            topology,
            tracker.presentation_revision(),
            tracker.foreground_revision(),
        );
        if self.revisions == Some(revisions) {
            return;
        }
        let previous = self.revisions.replace(revisions);
        let changed = previous.is_none_or(|old| old.0 != topology);
        if changed {
            self.screens = Workspaces::read();
        }
        let Some(screens) = self.screens.as_ref() else {
            self.records.clear();
            return;
        };
        let focus_changed = previous.is_none_or(|old| old.2 != revisions.2);
        let old_focus = self.foreground;
        if focus_changed {
            self.foreground = foreground_window();
        }

        let moved = tracker.take_completed_moves();
        let mut records = BTreeMap::new();
        for window in tracker.current_windows() {
            if window.taskbar_suppressed || tracker.fullscreen_window() == Some(window.id) {
                continue;
            }
            let key = window.key();
            let old = self.records.remove(&key);
            let focus_transition = focus_changed
                && (Some(window.id) == old_focus || Some(window.id) == self.foreground);
            let record =
                if changed || focus_transition || old.is_none() || moved.contains(&key) {
                    screens
                        .capture(key)
                        .map(|current| Record::observe(old.flatten(), current, screens))
                } else {
                    old.flatten()
                };
            records.insert(key, record);
        }
        self.records = records;
    }

    pub(crate) fn can_restore(&self, key: TrackedWindowKey) -> bool {
        let Some(Some(record)) = self.records.get(&key) else {
            return false;
        };
        let Some(screens) = &self.screens else {
            return false;
        };
        record
            .original
            .as_ref()
            .is_some_and(|original| original.can_restore(key, &record.current, screens))
    }

    /// Consume the offer even when Windows refuses or the window changed.
    pub(crate) fn restore(&mut self, key: TrackedWindowKey) -> bool {
        let Some(screens) = &self.screens else {
            return false;
        };
        let Some(Some(record)) = self.records.get_mut(&key) else {
            return false;
        };
        record
            .original
            .take()
            .is_some_and(|original| original.request_restore(key, &record.current, screens))
    }
}
