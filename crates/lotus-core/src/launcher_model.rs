use std::ops::Range;

use crate::search::{ApplicationEntry, SearchCatalog, SearchUsage, application_identity};

mod results;
pub use results::ResultList;

pub const DEFAULT_VISIBLE_RESULT_LIMIT: usize = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectionMove {
    Previous,
    Next,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CursorMove {
    Home,
    End,
    Previous,
    Next,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryEdit {
    DeleteBackward,
    DeletePreviousWord,
    DeleteForward,
    MoveCursor(CursorMove),
    SelectAll,
}

#[derive(Clone, Debug)]
pub struct LauncherModel {
    catalog: SearchCatalog,
    query: String,
    results: ResultList<usize>,
    cursor: usize,
    selection_anchor: Option<usize>,
    usage: SearchUsage,
}

impl LauncherModel {
    pub fn new(result_limit: usize) -> Self {
        Self {
            catalog: SearchCatalog::default(),
            query: String::new(),
            results: ResultList::new(result_limit),
            cursor: 0,
            selection_anchor: None,
            usage: SearchUsage::default(),
        }
    }

    pub fn with_usage(result_limit: usize, usage: SearchUsage) -> Self {
        Self {
            usage,
            ..Self::new(result_limit)
        }
    }

    pub fn reset(&mut self, catalog: SearchCatalog) {
        self.catalog = catalog;
        self.catalog.update_usage(&self.usage);
        self.reset_query();
    }

    pub fn reset_query(&mut self) {
        self.query.clear();
        self.cursor = 0;
        self.selection_anchor = None;
        self.refresh_results();
    }

    pub fn replace_catalog(&mut self, catalog: SearchCatalog) {
        let selected = self
            .results
            .current()
            .map(|&ordinal| application_identity(self.catalog.entry(ordinal)));
        self.catalog = catalog;
        self.catalog.update_usage(&self.usage);
        let ranked = self.catalog.ranked_indices(&self.query);
        // If a target vanished, wait for explicit navigation. A queued
        // Enter must not submit a different launch at the same position.
        let position = selected.map_or_else(
            || (self.results.total() == 0).then_some(0),
            |identity| {
                ranked.iter().position(|&ordinal| {
                    application_identity(self.catalog.entry(ordinal)) == identity
                })
            },
        );
        self.results.replace_at(ranked, position);
    }

    pub fn set_result_limit(&mut self, result_limit: usize) -> bool {
        self.results.set_limit(result_limit)
    }

    pub const fn result_limit(&self) -> usize {
        self.results.limit
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub const fn query_cursor(&self) -> usize {
        self.cursor
    }

    pub fn query_selection(&self) -> Option<Range<usize>> {
        self.selection_anchor.and_then(|anchor| {
            (anchor != self.cursor)
                .then_some(anchor.min(self.cursor)..anchor.max(self.cursor))
        })
    }

    pub fn results(&self) -> impl ExactSizeIterator<Item = &ApplicationEntry> + Clone {
        self.results
            .visible()
            .iter()
            .map(|&ordinal| self.catalog.entry(ordinal))
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.results.selected_index()
    }

    pub const fn visible_start(&self) -> usize {
        self.results.visible_start()
    }

    pub const fn total_results(&self) -> usize {
        self.results.total()
    }

    pub fn selected_entry(&self) -> Option<&ApplicationEntry> {
        self.results
            .selected()
            .map(|&ordinal| self.catalog.entry(ordinal))
    }

    pub fn record_launch(&mut self, entry: &ApplicationEntry) -> bool {
        let changed = self.usage.record_launch(entry);
        if changed {
            // Completions can arrive after Search has reopened. Update the
            // next ranking without changing the rows already on screen.
            self.catalog.update_usage(&self.usage);
        }
        changed
    }

    pub const fn usage(&self) -> &SearchUsage {
        &self.usage
    }

    pub fn push_character(&mut self, character: char) {
        let mut encoded = [0; 4];
        let _changed = self.insert_text(character.encode_utf8(&mut encoded));
    }

    pub fn insert_text(&mut self, text: &str) -> bool {
        let range = self.query_selection().unwrap_or(self.cursor..self.cursor);
        if range.is_empty() && text.is_empty() {
            return false;
        }
        self.replace_query_range(range, text);
        true
    }

    pub fn edit_query(&mut self, edit: QueryEdit) -> bool {
        match edit {
            QueryEdit::DeleteBackward => self.delete_backward(),
            QueryEdit::DeletePreviousWord => self.delete_previous_word(),
            QueryEdit::DeleteForward => self.delete_forward(),
            QueryEdit::MoveCursor(movement) => self.move_cursor(movement),
            QueryEdit::SelectAll => self.select_all(),
        }
    }

    pub fn backspace(&mut self) -> bool {
        self.edit_query(QueryEdit::DeleteBackward)
    }

    pub fn move_selection(&mut self, movement: SelectionMove) {
        self.results.move_selection(movement);
    }

    pub fn select_index(&mut self, index: usize) -> bool {
        self.results.select_index(index)
    }

    fn refresh_results(&mut self) {
        self.results
            .replace(self.catalog.ranked_indices(&self.query));
    }

    fn delete_backward(&mut self) -> bool {
        if let Some(selection) = self.query_selection() {
            self.replace_query_range(selection, "");
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        self.replace_query_range(self.cursor - 1..self.cursor, "");
        true
    }

    fn delete_forward(&mut self) -> bool {
        if let Some(selection) = self.query_selection() {
            self.replace_query_range(selection, "");
            return true;
        }
        if self.cursor == self.query.chars().count() {
            return false;
        }
        self.replace_query_range(self.cursor..self.cursor + 1, "");
        true
    }

    fn delete_previous_word(&mut self) -> bool {
        if let Some(selection) = self.query_selection() {
            self.replace_query_range(selection, "");
            return true;
        }

        let characters = self.query.chars().collect::<Vec<_>>();
        let mut start = self.cursor;
        while start != 0 && characters[start - 1].is_whitespace() {
            start -= 1;
        }
        while start != 0 && !characters[start - 1].is_whitespace() {
            start -= 1;
        }
        if start == self.cursor {
            return false;
        }

        self.replace_query_range(start..self.cursor, "");
        true
    }

    fn move_cursor(&mut self, movement: CursorMove) -> bool {
        let previous_cursor = self.cursor;
        let previous_anchor = self.selection_anchor;
        let character_count = self.query.chars().count();
        self.cursor = match (movement, self.query_selection()) {
            (CursorMove::Previous, Some(selection)) => selection.start,
            (CursorMove::Next, Some(selection)) => selection.end,
            (CursorMove::Home, _) => 0,
            (CursorMove::End, _) => character_count,
            (CursorMove::Previous, None) => self.cursor.saturating_sub(1),
            (CursorMove::Next, None) => self.cursor.saturating_add(1).min(character_count),
        };
        self.selection_anchor = None;
        self.cursor != previous_cursor || self.selection_anchor != previous_anchor
    }

    fn select_all(&mut self) -> bool {
        let character_count = self.query.chars().count();
        let changed = self.cursor != character_count
            || self.selection_anchor != (character_count != 0).then_some(0);
        self.cursor = character_count;
        self.selection_anchor = (character_count != 0).then_some(0);
        changed
    }

    fn replace_query_range(&mut self, range: Range<usize>, replacement: &str) {
        let byte_range = character_byte_index(&self.query, range.start)
            ..character_byte_index(&self.query, range.end);
        self.query.replace_range(byte_range, replacement);
        self.cursor = range.start + replacement.chars().count();
        self.selection_anchor = None;
        self.refresh_results();
    }
}

fn character_byte_index(text: &str, character_index: usize) -> usize {
    text.char_indices()
        .nth(character_index)
        .map_or(text.len(), |(index, _)| index)
}
