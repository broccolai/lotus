//! Stable row identity, interaction holds and scroll restoration for live data.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use iced::time::{Duration, Instant};
use iced::widget::container;
use iced::{Element, Fill};

mod observe;
pub(crate) use observe::scroll_with_height;
pub use observe::{observe, scroll, watch_row};

use crate::layout;

const SCROLL_HOLD: Duration = Duration::from_millis(600);
const SETTLE_DELAY: Duration = Duration::from_millis(400);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Revision {
    pub scope: String,
    pub sort: String,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Holds {
    pub panel: bool,
    pub editor: bool,
}

/// Forward observer input to the state that rendered the list.
#[derive(Clone, Debug)]
pub struct Input {
    generation: u64,
    change: Change,
}

#[derive(Clone, Debug)]
enum Change {
    Hover(bool),
    Press(bool),
    Focus(bool),
    Scroll,
    Geometry { epoch: u64, geometry: Geometry },
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SlotBounds {
    id: RowId,
    top: f32,
    height: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Geometry {
    rows: Vec<SlotBounds>,
    offset: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowId(u64);

#[derive(Clone, Copy)]
struct Anchor {
    id: RowId,
    offset: f32,
}

/// An entity in the presented order. The feature supplies its current contents.
pub struct Row<'a, K> {
    key: &'a K,
    id: RowId,
    eligible: bool,
    geometry: &'a Geometry,
}

impl<K> Row<'_, K> {
    pub const fn key(&self) -> &K {
        self.key
    }

    pub const fn eligible(&self) -> bool {
        self.eligible
    }

    /// Build an action only while the held key belongs to the current results.
    pub fn action<M>(&self, make: impl FnOnce() -> M) -> Option<M> {
        self.eligible.then(make)
    }

    /// Retain the measured slot for a held row whose payload has disappeared.
    pub fn height(&self, fallback: f32) -> f32 {
        self.geometry
            .rows
            .iter()
            .find(|bounds| bounds.id == self.id)
            .map_or(fallback, |bounds| bounds.height)
    }

    /// Show an inert placeholder at the row's measured height until it settles.
    pub fn unavailable<'a, M: 'a>(
        &self,
        label: impl Into<String>,
        fallback_height: f32,
    ) -> Element<'a, M> {
        container(layout::empty_state(label, None))
            .height(self.height(fallback_height))
            .width(Fill)
            .align_y(iced::Center)
            .clip(true)
            .into()
    }

    /// Mark the row for hover and scroll tracking and give Iced a stable key.
    pub fn content<'a, M: 'a>(&self, content: Element<'a, M>) -> (RowId, Element<'a, M>) {
        (self.id, observe::tagged_row(content, Some(self.id)))
    }
}

/// Stores keys and interaction state. Payloads, eligibility rules and dispatch
/// validation belong to the feature.
#[derive(Clone)]
pub struct State<K> {
    order: Vec<K>,
    desired: Vec<K>,
    eligible: HashSet<K>,
    ids: HashMap<K, RowId>,
    next_id: u64,
    revision: Option<Revision>,
    holds: Holds,
    hover: bool,
    pressed: bool,
    focus: bool,
    scroll_until: Option<Instant>,
    settle_at: Option<Instant>,
    geometry: Geometry,
    generation: u64,
    epoch: u64,
    anchor: Option<Anchor>,
}

impl<K> Default for State<K> {
    fn default() -> Self {
        Self {
            order: Vec::new(),
            desired: Vec::new(),
            eligible: HashSet::new(),
            ids: HashMap::new(),
            next_id: 0,
            revision: None,
            holds: Holds::default(),
            hover: false,
            pressed: false,
            focus: false,
            scroll_until: None,
            settle_at: None,
            geometry: Geometry::default(),
            generation: 0,
            epoch: 0,
            anchor: None,
        }
    }
}

impl<K> State<K> {
    /// Changes when the query changes and the widget tree needs fresh row state.
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    pub fn holding(&self, now: Instant) -> bool {
        self.hover
            || self.pressed
            || self.focus
            || self.holds.panel
            || self.holds.editor
            || self.scroll_until.is_some_and(|until| now < until)
    }

    /// Release pointer, focus and scroll holds when leaving the surface.
    pub fn release(&mut self) {
        self.hover = false;
        self.pressed = false;
        self.focus = false;
        self.scroll_until = None;
        self.settle_at = None;
    }

    pub fn input(&mut self, input: Input, now: Instant) {
        if input.generation != self.generation {
            return;
        }
        match input.change {
            Change::Geometry { epoch, geometry } => {
                if epoch == self.epoch {
                    self.geometry = geometry;
                }
                return;
            }
            Change::Hover(value) => self.hover = value,
            Change::Press(value) => self.pressed = value,
            Change::Focus(value) => self.focus = value,
            Change::Scroll => self.scroll_until = Some(now + SCROLL_HOLD),
            Change::Reset => self.release(),
        }
        self.settle_at = None;
    }
}

impl<K: Eq + Hash + Clone> State<K> {
    pub fn rows(&self) -> impl Iterator<Item = Row<'_, K>> {
        self.order.iter().map(|key| Row {
            key,
            id: self.ids[key],
            eligible: self.eligible(key),
            geometry: &self.geometry,
        })
    }

    /// Build a keyed column in presentation order. A missing payload retains its
    /// measured height while an interaction holds the slot. Only a genuinely empty
    /// presentation builds the fallback. Recheck eligibility when dispatching.
    pub fn present<'a, T, M: 'a>(
        &self,
        items: impl IntoIterator<Item = (K, T)>,
        unavailable: &str,
        fallback_height: f32,
        mut view: impl FnMut(&Row<'_, K>, T) -> Element<'a, M>,
        empty: impl FnOnce() -> Element<'a, M>,
    ) -> Element<'a, M> {
        if self.order.is_empty() {
            return empty();
        }
        let mut payloads: HashMap<_, _> = items.into_iter().collect();
        iced::widget::keyed_column(self.rows().map(|row| {
            let content = payloads.remove(row.key()).map_or_else(
                || row.unavailable(unavailable, fallback_height),
                |item| view(&row, item),
            );
            row.content(content)
        }))
        .into()
    }

    /// Use at dispatch time as well as when building an action for a held row.
    pub fn eligible(&self, key: &K) -> bool {
        self.eligible.contains(key)
    }

    /// Keep syncing while this is true, including when an interaction holds the order.
    pub fn pending(&self) -> bool {
        self.desired != self.order
    }

    /// Supply the latest ordered keys on feature changes and while a reorder is pending.
    /// A new scope starts at the top. An explicit sort can reveal the selected row.
    pub fn sync(
        &mut self,
        mut desired: Vec<K>,
        revision: Revision,
        selected: Option<&K>,
        holds: Holds,
        now: Instant,
    ) {
        if desired != self.desired {
            self.eligible.clear();
            desired.retain(|key| self.eligible.insert(key.clone()));
            self.desired = desired;
        }

        if self.revision.as_ref() != Some(&revision) {
            let same_scope = self
                .revision
                .as_ref()
                .is_some_and(|old| old.scope == revision.scope);
            self.release();
            self.holds = holds;
            self.generation = self.generation.wrapping_add(1);
            self.geometry = Geometry::default();
            self.revision = Some(revision);
            self.publish_order();
            self.anchor = selected
                .filter(|_| same_scope)
                .and_then(|key| self.ids.get(key).copied())
                .map(|id| Anchor { id, offset: 0.0 });
            return;
        }

        if self.holds != holds {
            self.settle_at = None;
        }
        self.holds = holds;
        if !self.pending() || self.holding(now) {
            self.settle_at = None;
            return;
        }

        let deadline = *self.settle_at.get_or_insert(now + SETTLE_DELAY);
        if now >= deadline {
            self.anchor = self.current_anchor();
            self.publish_order();
        }
    }

    fn publish_order(&mut self) {
        self.order.clone_from(&self.desired);
        self.ids.retain(|key, _| self.eligible.contains(key));
        for key in &self.order {
            self.ids.entry(key.clone()).or_insert_with(|| {
                let id = RowId(self.next_id);
                self.next_id = self.next_id.wrapping_add(1);
                id
            });
        }
        self.epoch = self.epoch.wrapping_add(1);
        self.settle_at = None;
    }

    fn current_anchor(&self) -> Option<Anchor> {
        let first_visible = self
            .geometry
            .rows
            .iter()
            .find(|bounds| bounds.top + bounds.height > self.geometry.offset)?;
        let index = self
            .order
            .iter()
            .position(|key| self.ids[key] == first_visible.id)?;
        let key = (0..self.order.len()).find_map(|distance| {
            [index.checked_sub(distance), index.checked_add(distance)]
                .into_iter()
                .flatten()
                .filter_map(|index| self.order.get(index))
                .find(|key| self.eligible(key))
        })?;
        Some(Anchor {
            id: self.ids[key],
            offset: first_visible.top - self.geometry.offset,
        })
    }
}
