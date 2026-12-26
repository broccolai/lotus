use std::ops::Range;
use std::path::{Path, PathBuf};

use lotus_core::application::ApplicationEntry;
use lotus_core::input::{CursorMove, QueryEdit, SelectionMove};

use crate::catalog::{SearchCatalog, application_identity};
use crate::controller::SearchSubmission;
use crate::usage::SearchUsage;

mod results;
pub(crate) use results::ResultList;

#[derive(Clone, Debug)]
enum Row {
    Application(usize),
    File(usize),
}

#[derive(Clone, Debug)]
pub struct LauncherModel {
    catalog: SearchCatalog,
    query: String,
    results: ResultList<Row>,
    files: Vec<PathBuf>,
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
            files: Vec::new(),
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
        let previous = std::mem::replace(&mut self.catalog, catalog);
        self.catalog.update_usage(&self.usage);
        let ranked = self.catalog.ranked_indices(&self.query);
        // File indices belong to the current query and survive app discovery.
        // A vanished target must never transfer Enter to another row.
        let position = match self.results.current() {
            Some(Row::File(index)) => Some(ranked.len() + index),
            Some(Row::Application(index)) => {
                let identity = application_identity(previous.entry(*index));
                ranked.iter().position(|&ordinal| {
                    application_identity(self.catalog.entry(ordinal)) == identity
                })
            }
            None => (self.results.total() == 0).then_some(0),
        };
        self.results.replace_at(
            ranked
                .into_iter()
                .map(Row::Application)
                .chain((0..self.files.len()).map(Row::File))
                .collect(),
            position,
        );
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

    pub fn results(&self) -> impl Iterator<Item = &ApplicationEntry> + Clone {
        self.results.visible().iter().filter_map(|row| match row {
            Row::Application(index) => Some(self.catalog.entry(*index)),
            Row::File(_) => None,
        })
    }

    pub fn append_files(&mut self, paths: Vec<PathBuf>) {
        let start = self.files.len();
        self.files.extend(paths);
        self.results
            .append((start..self.files.len()).map(Row::File));
    }

    pub fn files(&self) -> impl Iterator<Item = &Path> {
        self.results.visible().iter().filter_map(|row| match row {
            Row::File(index) => Some(self.files[*index].as_path()),
            Row::Application(_) => None,
        })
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

    pub fn submission(&self) -> Option<SearchSubmission> {
        Some(match self.results.selected()? {
            Row::Application(index) => SearchSubmission::Application(
                self.catalog.entry(*index).clone(),
                self.query.clone(),
            ),
            Row::File(index) => SearchSubmission::File(self.files[*index].clone()),
        })
    }

    pub fn record_launch(&mut self, entry: &ApplicationEntry, query: &str) -> bool {
        let changed = self.usage.record_launch(entry, query);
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
        let retained = self
            .query
            .chars()
            .take(range.start)
            .chain(self.query.chars().skip(range.end))
            .map(char::len_utf16)
            .sum::<usize>();
        if text.encode_utf16().take(crate::MAX_QUERY_UTF16 + 1).count() + retained
            > crate::MAX_QUERY_UTF16
        {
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

    pub fn move_selection(&mut self, movement: SelectionMove) {
        self.results.move_selection(movement);
    }

    pub fn select_index(&mut self, index: usize) -> bool {
        self.results.select_index(index)
    }

    fn refresh_results(&mut self) {
        self.files.clear();
        self.results.replace(
            self.catalog
                .ranked_indices(&self.query)
                .into_iter()
                .map(Row::Application)
                .collect(),
        );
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
