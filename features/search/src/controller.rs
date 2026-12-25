use std::time::Instant;

use lotus_core::application::ApplicationEntry;
use lotus_core::input::{QueryEdit, SelectionMove};

use crate::calculator::{Calculation, calculate};
use crate::catalog::SearchCatalog;
use crate::command::{
    CommandEntry, CommandId, CommandSet, command_query, matching_commands,
};
use crate::model::{LauncherModel, ResultList};
use crate::usage::SearchUsage;

const ANIMATION_MILLISECONDS: u128 = 140;
const COMPLETE_PROGRESS: u16 = 1_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SearchMode {
    Applications,
    Commands,
    Calculator,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CatalogRevision {
    pub generation: u64,
    pub projection: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueryCursor {
    pub(crate) position: usize,
    pub(crate) selection: Option<std::ops::Range<usize>>,
}

pub struct SearchController {
    model: LauncherModel,
    catalog_revision: Option<CatalogRevision>,
    command_set: CommandSet,
    active: ActiveResults,
}

enum ActiveResults {
    Applications,
    Commands(ResultList<CommandEntry>),
    Calculator(Calculation),
}

pub enum SearchSubmission {
    Application(ApplicationEntry),
    Command(CommandId),
    Calculation(String),
}

impl SearchController {
    pub fn new(result_limit: usize, usage: SearchUsage, command_set: CommandSet) -> Self {
        Self {
            model: LauncherModel::with_usage(result_limit, usage),
            catalog_revision: None,
            command_set,
            active: ActiveResults::Applications,
        }
    }

    /// Opening an unchanged catalog resets the query without rebuilding the index.
    pub fn begin(
        &mut self,
        revision: CatalogRevision,
        compose: impl FnOnce() -> SearchCatalog,
    ) {
        if self.catalog_revision == Some(revision) {
            self.model.reset_query();
        } else {
            self.model.reset(compose());
            self.catalog_revision = Some(revision);
        }
        self.refresh_special_results();
    }

    /// Background discovery preserves the active query and the selected launch target.
    pub fn refresh_catalog(
        &mut self,
        revision: CatalogRevision,
        compose: impl FnOnce() -> SearchCatalog,
    ) -> bool {
        if self.catalog_revision.is_some_and(|current| {
            current == revision || current.generation > revision.generation
        }) {
            return false;
        }
        self.model.replace_catalog(compose());
        self.catalog_revision = Some(revision);
        true
    }

    pub fn push_character(&mut self, character: char) {
        self.model.push_character(character);
        self.refresh_special_results();
    }

    pub fn edit_query(&mut self, edit: QueryEdit) -> bool {
        let changed = self.model.edit_query(edit);
        if changed && !matches!(edit, QueryEdit::MoveCursor(_) | QueryEdit::SelectAll) {
            self.refresh_special_results();
        }
        changed
    }

    pub fn insert_text(&mut self, text: &str) -> bool {
        let changed = self.model.insert_text(text);
        if changed {
            self.refresh_special_results();
        }
        changed
    }

    pub fn move_selection(&mut self, direction: SelectionMove) {
        match &mut self.active {
            ActiveResults::Applications => self.model.move_selection(direction),
            ActiveResults::Commands(commands) => commands.move_selection(direction),
            ActiveResults::Calculator(_) => {}
        }
    }

    pub fn select_index(&mut self, index: usize) -> bool {
        match &mut self.active {
            ActiveResults::Applications => self.model.select_index(index),
            ActiveResults::Commands(commands) => commands.select_index(index),
            ActiveResults::Calculator(_) => false,
        }
    }

    pub fn set_result_limit(&mut self, result_limit: usize) -> bool {
        if let ActiveResults::Commands(commands) = &mut self.active {
            commands.set_limit(result_limit);
        }
        self.model.set_result_limit(result_limit)
    }

    pub fn query(&self) -> &str {
        self.model.query()
    }

    pub fn query_cursor(&self) -> QueryCursor {
        QueryCursor {
            position: self.model.query_cursor(),
            selection: self.model.query_selection(),
        }
    }

    pub const fn mode(&self) -> SearchMode {
        match self.active {
            ActiveResults::Applications => SearchMode::Applications,
            ActiveResults::Commands(_) => SearchMode::Commands,
            ActiveResults::Calculator(_) => SearchMode::Calculator,
        }
    }

    pub fn results(&self) -> impl ExactSizeIterator<Item = &ApplicationEntry> + Clone {
        let count = if self.mode() == SearchMode::Applications {
            self.model.result_limit()
        } else {
            0
        };
        self.model.results().take(count)
    }

    pub fn commands(&self) -> &[CommandEntry] {
        match &self.active {
            ActiveResults::Commands(commands) => commands.visible(),
            _ => &[],
        }
    }

    pub fn selected_index(&self) -> Option<usize> {
        match &self.active {
            ActiveResults::Applications => self.model.selected_index(),
            ActiveResults::Commands(commands) => commands.selected_index(),
            ActiveResults::Calculator(_) => (self.model.result_limit() != 0).then_some(0),
        }
    }

    pub fn visible_start(&self) -> usize {
        match &self.active {
            ActiveResults::Applications => self.model.visible_start(),
            ActiveResults::Commands(commands) => commands.visible_start(),
            ActiveResults::Calculator(_) => 0,
        }
    }

    pub fn total_results(&self) -> usize {
        match &self.active {
            ActiveResults::Applications => self.model.total_results(),
            ActiveResults::Commands(commands) => commands.total(),
            ActiveResults::Calculator(_) => 1,
        }
    }

    pub fn selected_calculation(&self) -> Option<&Calculation> {
        match &self.active {
            ActiveResults::Calculator(value) if self.model.result_limit() != 0 => {
                Some(value)
            }
            _ => None,
        }
    }

    pub fn submission(&self) -> Option<SearchSubmission> {
        match &self.active {
            ActiveResults::Applications => self
                .model
                .selected_entry()
                .cloned()
                .map(SearchSubmission::Application),
            ActiveResults::Commands(commands) => commands
                .selected()
                .map(|command| SearchSubmission::Command(command.id)),
            ActiveResults::Calculator(_) => {
                self.selected_calculation().map(|calculation| {
                    SearchSubmission::Calculation(calculation.value.clone())
                })
            }
        }
    }

    pub fn record_launch(&mut self, entry: &ApplicationEntry) -> bool {
        self.model.record_launch(entry)
    }

    pub fn usage(&self) -> &SearchUsage {
        self.model.usage()
    }

    fn refresh_special_results(&mut self) {
        let query = self.model.query();
        self.active = if let Some(query) = command_query(query) {
            let mut commands = ResultList::new(self.model.result_limit());
            commands.replace(matching_commands(query, self.command_set));
            ActiveResults::Commands(commands)
        } else if let Some(value) = calculate(query) {
            ActiveResults::Calculator(value)
        } else {
            ActiveResults::Applications
        };
    }
}

pub struct SearchPresentation {
    started: Option<Instant>,
    progress: u16,
}

impl Default for SearchPresentation {
    fn default() -> Self {
        Self {
            started: None,
            progress: COMPLETE_PROGRESS,
        }
    }
}

impl SearchPresentation {
    pub fn begin(&mut self) {
        self.started = Some(Instant::now());
        self.progress = 0;
    }

    pub fn finish(&mut self) {
        self.started = None;
        self.progress = COMPLETE_PROGRESS;
    }

    pub const fn is_animating(&self) -> bool {
        self.started.is_some()
    }

    pub const fn progress(&self) -> u16 {
        self.progress
    }

    pub fn advance(&mut self) {
        let Some(started) = self.started else {
            return;
        };
        let elapsed = started.elapsed().as_millis().min(ANIMATION_MILLISECONDS);
        self.progress =
            u16::try_from(elapsed * u128::from(COMPLETE_PROGRESS) / ANIMATION_MILLISECONDS)
                .unwrap_or(COMPLETE_PROGRESS);
        if self.progress == COMPLETE_PROGRESS {
            self.started = None;
        }
    }
}
