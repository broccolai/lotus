use super::SelectionMove;

/// Search selection is absolute. Scene and pointer indices are relative to the
/// visible slice. A temporary zero capacity keeps the cursor but exposes no target.
#[derive(Clone, Debug)]
pub struct ResultList<T> {
    items: Vec<T>,
    selected: Option<usize>,
    start: usize,
    pub(super) limit: usize,
}

impl<T> ResultList<T> {
    pub const fn new(limit: usize) -> Self {
        Self {
            items: Vec::new(),
            selected: None,
            start: 0,
            limit,
        }
    }

    pub fn replace(&mut self, items: Vec<T>) {
        self.replace_at(items, Some(0));
    }

    pub(super) fn replace_at(&mut self, items: Vec<T>, selected: Option<usize>) {
        self.items = items;
        self.selected = selected.filter(|&index| index < self.items.len());
        self.reveal_selection();
    }

    pub(super) fn append(&mut self, items: impl IntoIterator<Item = T>) {
        // Preserve both the cursor and the absence of a selection on late arrivals.
        self.items.extend(items);
    }

    pub fn set_limit(&mut self, limit: usize) -> bool {
        if self.limit == limit {
            return false;
        }
        self.limit = limit;
        self.reveal_selection();
        true
    }

    pub const fn total(&self) -> usize {
        self.items.len()
    }

    pub const fn visible_start(&self) -> usize {
        self.start
    }

    pub fn visible(&self) -> &[T] {
        let end = self.start.saturating_add(self.limit).min(self.total());
        &self.items[self.start..end]
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.selected?
            .checked_sub(self.start)
            .filter(|&row| row < self.limit)
    }

    pub fn selected(&self) -> Option<&T> {
        self.visible().get(self.selected_index()?)
    }

    pub(super) fn current(&self) -> Option<&T> {
        self.items.get(self.selected?)
    }

    pub fn select_index(&mut self, row: usize) -> bool {
        if row >= self.visible().len() || self.selected_index() == Some(row) {
            return false;
        }
        self.selected = Some(self.start + row);
        true
    }

    pub fn move_selection(&mut self, direction: SelectionMove) {
        if self.visible().is_empty() {
            return;
        }
        self.selected = Some(match (self.selected, direction) {
            (None, _) => self.start,
            (Some(index), SelectionMove::Previous) => index.saturating_sub(1),
            (Some(index), SelectionMove::Next) => (index + 1).min(self.total() - 1),
        });
        self.reveal_selection();
    }

    fn reveal_selection(&mut self) {
        self.start = self.start.min(self.total().saturating_sub(self.limit));
        if self.limit == 0 {
            self.start = 0;
        } else if let Some(index) = self.selected {
            self.start = self
                .start
                .clamp((index + 1).saturating_sub(self.limit), index);
        }
    }
}
