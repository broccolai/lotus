use std::collections::{HashMap, VecDeque};
use std::time::Instant;

use super::{DockItem, DockItemIdentity, DockScene, EXIT_DURATION};

impl<Asset: Clone> DockScene<Asset> {
    /// Keep departing items in their slots until their own fade finishes.
    pub fn transition_items(&mut self, current: Vec<DockItem<Asset>>, now: Instant) {
        let mut positions = HashMap::<&DockItemIdentity, VecDeque<usize>>::new();
        for (position, item) in current.iter().enumerate() {
            positions
                .entry(&item.identity)
                .or_default()
                .push_back(position);
        }
        let mut visuals = current.iter().cloned().map(Some).collect::<Vec<_>>();
        let mut transition = Vec::with_capacity(self.items.len().max(current.len()));
        for previous in &self.items {
            let position = positions
                .get_mut(&previous.identity)
                .and_then(VecDeque::pop_front);
            if let Some(position) = position {
                transition.push(
                    visuals[position]
                        .take()
                        .expect("each position is consumed once"),
                );
            } else if !exit_finished(previous, now) {
                let mut departing = previous.clone();
                departing.source_index = usize::MAX;
                departing.exit_started.get_or_insert(now);
                transition.push(departing);
            }
        }
        transition.extend(visuals.into_iter().flatten());
        if transition.iter().any(DockItem::is_exiting) {
            self.replace_items(transition);
            self.departure_targets = Some(current);
        } else {
            self.replace_items(current);
        }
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
        self.hit_regions.take();
        if !self.has_departures()
            && let Some(targets) = self.departure_targets.take()
        {
            self.replace_items(targets);
        }
        true
    }
}

fn exit_finished<Asset>(item: &DockItem<Asset>, now: Instant) -> bool {
    item.exit_started
        .is_some_and(|started| now.saturating_duration_since(started) >= EXIT_DURATION)
}
