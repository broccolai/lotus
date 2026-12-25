use std::collections::{BTreeMap, BTreeSet};

pub use lotus_core::input::CycleDirection as Direction;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReconcileOutcome {
    Unchanged,
    Refreshed,
    Pruned { removed: usize },
    Empty { removed: usize },
}

pub struct RecentOrder<K> {
    items: Vec<K>,
}

impl<K> Default for RecentOrder<K> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<K: Copy + Ord> RecentOrder<K> {
    pub fn record(&mut self, item: K) {
        self.items.retain(|candidate| *candidate != item);
        self.items.insert(0, item);
    }

    pub fn arrange<T>(&mut self, mut items: Vec<T>, identity: impl Fn(&T) -> K) -> Vec<T> {
        let live = items.iter().map(&identity).collect();
        self.retain(&live);
        let rank = self
            .items
            .iter()
            .enumerate()
            .map(|(index, key)| (*key, index))
            .collect::<BTreeMap<_, _>>();
        // Stable sort keeps tracker order for windows without activation history.
        items.sort_by_key(|item| rank.get(&identity(item)).copied().unwrap_or(usize::MAX));
        items
    }

    pub fn retain(&mut self, live: &BTreeSet<K>) {
        self.items.retain(|key| live.contains(key));
    }
}

pub struct SwitcherSession<T> {
    items: Vec<T>,
    selected: usize,
    direction: Direction,
}

impl<T> SwitcherSession<T> {
    /// An eligible foreground has just been promoted to the head of the list.
    pub fn begin(
        items: Vec<T>,
        direction: Direction,
        foreground_first: bool,
    ) -> Option<Self> {
        if items.is_empty() {
            return None;
        }
        let selected = match direction {
            Direction::Forward if foreground_first && items.len() > 1 => 1,
            Direction::Forward => 0,
            Direction::Reverse => items.len() - 1,
        };
        Some(Self {
            items,
            selected,
            direction,
        })
    }

    pub fn cycle_by(&mut self, delta: i32) {
        if delta != 0 {
            self.direction = if delta > 0 {
                Direction::Forward
            } else {
                Direction::Reverse
            };
        }
        let length = i64::try_from(self.items.len()).unwrap_or(i64::MAX);
        let selected = i64::try_from(self.selected).unwrap_or_default();
        self.selected = usize::try_from((selected + i64::from(delta)).rem_euclid(length))
            .unwrap_or_default();
    }

    /// Keep the order captured on Alt-down. Newly opened windows join next time.
    pub fn reconcile<'a, K: Ord>(
        &mut self,
        latest: impl IntoIterator<Item = &'a T>,
        identity: impl Fn(&T) -> K,
    ) -> ReconcileOutcome
    where
        T: Clone + PartialEq + 'a,
    {
        let current = latest
            .into_iter()
            .map(|item| (identity(item), item))
            .collect::<BTreeMap<_, _>>();
        let mut outcome = self.retain(|item| current.contains_key(&identity(item)));
        if matches!(outcome, ReconcileOutcome::Empty { .. }) {
            return outcome;
        }

        for item in &mut self.items {
            if let Some(&updated) = current.get(&identity(item))
                && updated != item
            {
                item.clone_from(updated);
                if outcome == ReconcileOutcome::Unchanged {
                    outcome = ReconcileOutcome::Refreshed;
                }
            }
        }
        outcome
    }

    /// If the selection disappears, continue in the last navigation direction.
    /// Empty signals dismissal and leaves the non-empty session intact until hidden.
    pub fn retain(&mut self, keep: impl Fn(&T) -> bool) -> ReconcileOutcome {
        let original = self.items.len();
        if !self.items.iter().any(&keep) {
            return ReconcileOutcome::Empty { removed: original };
        }

        let before = self.items[..self.selected]
            .iter()
            .filter(|item| keep(item))
            .count();
        let selected_survives = keep(self.selected());
        self.items.retain(keep);

        if original == self.items.len() {
            return ReconcileOutcome::Unchanged;
        }
        self.selected = match (selected_survives, self.direction) {
            (true, _) => before,
            (false, Direction::Forward) => before % self.items.len(),
            (false, Direction::Reverse) => {
                before.checked_sub(1).unwrap_or(self.items.len() - 1)
            }
        };
        ReconcileOutcome::Pruned {
            removed: original - self.items.len(),
        }
    }

    pub const fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn selected(&self) -> &T {
        &self.items[self.selected]
    }

    pub fn items(&self) -> &[T] {
        &self.items
    }
}
