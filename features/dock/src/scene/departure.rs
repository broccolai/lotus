use std::collections::HashMap;
use std::time::Instant;

use super::{DockItem, DockScene, EXIT_DURATION};

impl<Asset: Clone> DockScene<Asset> {
    /// Give live items their final slots immediately. Keep the old surface wide
    /// enough to paint the closing gap until the last departure settles.
    pub fn transition_items(&mut self, mut current: Vec<DockItem<Asset>>, now: Instant) {
        if self.reduced_motion {
            self.replace_items(current);
            return;
        }

        let reserved = self.reserved_slots.max(self.live_count());
        let mut remaining = HashMap::new();
        for item in &current {
            *remaining.entry(item.identity.clone()).or_insert(0_usize) += 1;
        }
        for mut previous in self.items.drain(..) {
            if let Some(count) = remaining.get_mut(&previous.identity)
                && *count > 0
            {
                *count -= 1;
            } else if !exit_finished(&previous, now) {
                previous.source_index = usize::MAX;
                previous.exit_started.get_or_insert(now);
                current.push(previous);
            }
        }
        self.replace_items(current);
        if self.has_departures() {
            self.reserved_slots = reserved;
        }
    }

    pub(super) fn live_count(&self) -> usize {
        self.items.iter().filter(|item| !item.is_exiting()).count()
    }

    pub fn has_departures(&self) -> bool {
        self.items.iter().any(DockItem::is_exiting)
    }

    pub fn advance_departure(&mut self, now: Instant) -> bool {
        let previous_length = self.items.len();
        self.items.retain(|item| !exit_finished(item, now));
        if self.items.len() == previous_length {
            return false;
        }
        if !self.has_departures() {
            self.reserved_slots = 0;
        }
        self.hit_regions.take();
        true
    }
}

fn exit_finished<Asset>(item: &DockItem<Asset>, now: Instant) -> bool {
    item.exit_started
        .is_some_and(|started| now.saturating_duration_since(started) >= EXIT_DURATION)
}
