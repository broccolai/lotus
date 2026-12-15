//! Searchable choice lists with stable identity and keyboard selection.

use iced::widget::operation::{AbsoluteOffset, scroll_to};
use iced::widget::{Space, column, container, sensor};
use iced::{Element, Font, Length, Task};
use lotus_framework_core::theme::metrics::{GAP, ROW};

use crate::fields::{self, EntryKind};
use crate::icons::Icon;
use crate::theme::TextRole;
use crate::{controls, focus, layout, typography};

const LIST_HEIGHT: f32 = ROW * 6.0;

pub struct Entry<'a, Id> {
    pub id: Id,
    pub label: &'a str,
    pub detail: Option<&'a str>,
    pub preview: Option<Preview>,
    pub secondary: Option<Secondary<'a>>,
}

#[derive(Clone, Copy)]
pub enum Preview {
    Icon(Icon),
    Font(Font),
}

#[derive(Clone, Copy)]
pub struct Secondary<'a> {
    pub icon: Icon,
    pub label: &'a str,
}

pub enum Selection<Id> {
    Choose(Id),
    Secondary(Id),
}

#[derive(Clone, Debug)]
pub enum Event<Id> {
    Query(String),
    Previous,
    Next,
    Choose(Id),
    Secondary(Id),
    Scroll { top: f32, height: f32 },
    Resized(f32),
}

pub struct State<Id> {
    id: &'static str,
    query: String,
    active: Option<Id>,
    top: f32,
    height: f32,
}

impl<Id: Clone + Eq + Send + 'static> State<Id> {
    pub fn new(id: &'static str, selected: Option<Id>) -> Self {
        Self {
            id,
            query: String::new(),
            active: selected,
            top: 0.0,
            height: LIST_HEIGHT,
        }
    }

    /// Applies a picker event and returns the chosen identity and any scroll task.
    pub fn update(
        &mut self,
        event: Event<Id>,
        entries: &[Entry<'_, Id>],
    ) -> (Option<Selection<Id>>, Task<Event<Id>>) {
        match event {
            Event::Query(query) => {
                let active = self.active.clone().or_else(|| {
                    self.matches(entries).first().map(|entry| entry.id.clone())
                });
                self.query = query;
                let matches = self.matches(entries);
                let retained = active.as_ref().and_then(|active| {
                    matches.iter().position(|entry| &entry.id == active)
                });
                if let Some(index) = retained {
                    self.active = active;
                    (None, self.reveal(index))
                } else {
                    self.active = None;
                    (None, self.scroll(0.0))
                }
            }
            Event::Previous | Event::Next => {
                let matches = self.matches(entries);
                let Some(index) = self.index(&matches) else {
                    return (None, Task::none());
                };
                let next = if matches!(event, Event::Previous) {
                    index.saturating_sub(1)
                } else {
                    (index + 1).min(matches.len() - 1)
                };
                self.active = Some(matches[next].id.clone());
                (None, self.reveal(next))
            }
            Event::Choose(id) => {
                let chosen = self
                    .matches(entries)
                    .into_iter()
                    .any(|entry| entry.id == id)
                    .then_some(id);
                (chosen.map(Selection::Choose), Task::none())
            }
            Event::Secondary(id) => {
                let chosen = self
                    .matches(entries)
                    .into_iter()
                    .any(|entry| entry.id == id && entry.secondary.is_some())
                    .then_some(Selection::Secondary(id));
                (chosen, Task::none())
            }
            Event::Scroll { top, height } => {
                self.top = top;
                self.height = height;
                (None, Task::none())
            }
            Event::Resized(height) => {
                self.height = height;
                let matches = self.matches(entries);
                let task = self
                    .index(&matches)
                    .map_or_else(Task::none, |index| self.reveal(index));
                (None, task)
            }
        }
    }

    fn reveal(&mut self, index: usize) -> Task<Event<Id>> {
        // The fixed row height keeps the layout and the scroll calculation aligned.
        #[allow(clippy::cast_precision_loss)]
        let row = (index as f32) * ROW;
        if row < self.top {
            self.scroll(row)
        } else if row + ROW > self.top + self.height {
            self.scroll((row + ROW - self.height).max(0.0))
        } else {
            Task::none()
        }
    }

    fn scroll(&mut self, top: f32) -> Task<Event<Id>> {
        self.top = top;
        scroll_to(
            self.id,
            AbsoluteOffset {
                x: None,
                y: Some(top),
            },
        )
    }

    fn matches<'a, 'b>(&self, entries: &'a [Entry<'b, Id>]) -> Vec<&'a Entry<'b, Id>> {
        let query = self.query.trim().to_lowercase();
        entries
            .iter()
            .filter(|entry| {
                query.is_empty()
                    || entry.label.to_lowercase().contains(&query)
                    || entry
                        .detail
                        .is_some_and(|detail| detail.to_lowercase().contains(&query))
            })
            .collect()
    }

    fn index(&self, matches: &[&Entry<'_, Id>]) -> Option<usize> {
        self.active
            .as_ref()
            .and_then(|active| matches.iter().position(|entry| &entry.id == active))
            .or_else(|| (!matches.is_empty()).then_some(0))
    }
}

pub fn view<Id: Clone + Eq + Send + 'static>(
    state: &State<Id>,
    entries: &[Entry<'_, Id>],
) -> Element<'static, Event<Id>> {
    let matches = state.matches(entries);
    let active = state.index(&matches);
    let submit = active.map(|index| Event::Choose(matches[index].id.clone()));
    let mut field =
        fields::Input::new(EntryKind::Search, "Search", &state.query).on_edit(Event::Query);
    if let Some(submit) = submit {
        field = field.on_submit(submit);
    }
    let search = field.view();
    let search = focus::input_arrows(search, Event::Previous, Event::Next);
    let list = if matches.is_empty() {
        layout::empty_state("No matches", None)
    } else {
        let previews = matches
            .iter()
            .any(|entry| matches!(entry.preview, Some(Preview::Icon(_))));
        let actions = matches.iter().any(|entry| entry.secondary.is_some());
        let rows = column(matches.into_iter().enumerate().map(|(index, entry)| {
            entry_row(entry, active == Some(index), previews, actions)
        }));
        let list = layout::scrollable_area(rows)
            .id(state.id)
            .height(Length::Shrink)
            .on_scroll(|viewport| Event::Scroll {
                top: viewport.absolute_offset().y,
                height: viewport.bounds().height,
            });
        sensor(container(list).max_height(LIST_HEIGHT))
            .on_resize(|size| Event::Resized(size.height))
            .into()
    };
    column![search, list].spacing(GAP).into()
}

fn entry_row<Id: Clone + 'static>(
    entry: &Entry<'_, Id>,
    selected: bool,
    previews: bool,
    actions: bool,
) -> Element<'static, Event<Id>> {
    let title = match entry.preview {
        Some(Preview::Font(font)) => {
            typography::ellipsized_with_font(entry.label, TextRole::Body, font)
        }
        _ => typography::ellipsized(entry.label, TextRole::Body),
    };
    let detail = entry
        .detail
        .map(|detail| typography::ellipsized(detail, TextRole::Caption));
    let text = layout::text_stack(title, detail);
    let body = if previews {
        let icon = match entry.preview {
            Some(Preview::Icon(icon)) => icon.glyph(),
            _ => Space::new().width(16).into(),
        };
        layout::actions([icon, text])
    } else {
        text
    };
    let row = layout::ListRow::new(body, Some(Event::Choose(entry.id.clone())))
        .selected(selected)
        .view();
    if actions {
        let action = entry.secondary.map(|action| {
            controls::IconButton::new(action.icon, Event::Secondary(entry.id.clone()))
                .hint(action.label)
                .view()
        });
        layout::trailing_action(row, action)
    } else {
        row
    }
}
