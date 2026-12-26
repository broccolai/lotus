use std::collections::BTreeMap;

use iced::Element;
use iced::widget::{column, image};
use lotus_framework_ui::controls::{self, ActionHeight, Button};
use lotus_framework_ui::fields::{self, EntryKind};
use lotus_framework_ui::layout::{ArtworkActionRow, ArtworkRowSize, RowAction};
use lotus_framework_ui::status::{self, Kind};
use lotus_framework_ui::theme::TextRole;
use lotus_framework_ui::{interaction, layout, settings, typography};
use lotus_settings_protocol::{
    APP_QUERY_LIMIT, AppIssue, AppPage, AppRequest, AppRow, AppThumbnails,
};

#[derive(Clone, Debug)]
pub(super) enum Event {
    Query(String),
    Page(u16),
    Choose(u64),
    Restore(u64),
    AllApps,
}

#[derive(Default)]
pub(super) struct State {
    query: String,
    listed_query: Option<String>,
    results: AppPage,
    thumbnails: BTreeMap<u64, image::Handle>,
    focus_request: Option<u64>,
}

impl State {
    pub(super) const fn is_dirty(&self) -> bool {
        self.results.dirty
    }

    pub(super) fn set_query(&mut self, mut query: String) {
        if let Some((end, _)) = query.char_indices().nth(APP_QUERY_LIMIT) {
            query.truncate(end);
        }
        self.query = query;
        self.focus_request = None;
    }

    pub(super) fn refresh(&mut self) {
        if !self.results.focused {
            self.listed_query = None;
        }
    }

    pub(super) fn saved(&mut self) {
        self.results.dirty = false;
        self.refresh();
    }

    pub(super) fn receive(&mut self, page: AppPage) {
        self.thumbnails.clear();
        self.results = page;
    }

    pub(super) fn receive_thumbnails(&mut self, batch: AppThumbnails) {
        if batch.revision != self.results.revision {
            return;
        }
        self.thumbnails
            .extend(batch.items.into_iter().filter_map(|thumbnail| {
                if !self.results.rows.iter().any(|row| row.key == thumbnail.key) {
                    return None;
                }
                let rgba = thumbnail.rgba()?;
                Some((
                    thumbnail.key,
                    image::Handle::from_rgba(thumbnail.width, thumbnail.height, rgba),
                ))
            }));
    }

    pub(super) fn focus(&mut self, key: u64) {
        self.focus_request = Some(key);
    }

    pub(super) fn next_request(&mut self) -> Option<AppRequest> {
        if let Some(key) = self.focus_request.take() {
            self.query.clear();
            self.listed_query = Some(String::new());
            self.clear_results();
            return Some(AppRequest::Focus(key));
        }
        if self.listed_query.as_deref() == Some(&self.query) {
            return None;
        }
        Some(self.list(0))
    }

    fn list(&mut self, page: u16) -> AppRequest {
        if self.listed_query.as_deref() != Some(&self.query) {
            self.clear_results();
        }
        self.listed_query = Some(self.query.clone());
        AppRequest::List {
            query: self.query.clone(),
            page,
        }
    }

    fn clear_results(&mut self) {
        self.results.rows.clear();
        self.results.issue = None;
        self.results.focused = false;
        self.thumbnails.clear();
    }

    pub(super) fn action(&mut self, event: &Event) -> Option<AppRequest> {
        match *event {
            Event::AllApps if self.results.focused => {
                self.listed_query = None;
                self.query.clear();
                Some(self.list(0))
            }
            Event::Page(page) if self.results.page != page => Some(self.list(page)),
            Event::Choose(key) if self.results.rows.iter().any(|row| row.key == key) => {
                Some(AppRequest::ChooseIcon(key))
            }
            Event::Restore(key)
                if self
                    .results
                    .rows
                    .iter()
                    .any(|row| row.key == key && row.customized) =>
            {
                Some(AppRequest::RestoreIcon(key))
            }
            _ => None,
        }
    }

    pub(super) fn view(&self, working: bool) -> Element<'_, Event> {
        let search = fields::Input::new(EntryKind::Search, "Search apps", &self.query)
            .on_edit(Event::Query)
            .view();
        let matches_query = self.listed_query.as_deref() == Some(&self.query);
        let utility = if self.results.focused {
            Some(controls::link(
                "All apps",
                (!working).then_some(Event::AllApps),
            ))
        } else if matches_query
            && !self.results.rows.is_empty()
            && (self.results.page > 0 || self.results.has_next)
        {
            Some(self.pagination(working))
        } else {
            None
        };
        let heading = lotus_framework_ui::workspace::heading("App icons", None, utility);
        let mut header = column![heading, search].spacing(8);
        if let Some(issue) = self.results.issue {
            header = header
                .push(status::Notice::new(Kind::Attention, issue_message(issue)).view());
        }

        let results = if !matches_query || (working && self.results.rows.is_empty()) {
            status::Notice::new(Kind::Waiting, "Looking for apps…").view()
        } else if self.results.rows.is_empty() {
            let message = if self.query.trim().is_empty() {
                "No apps are available yet."
            } else {
                "No matching apps."
            };
            layout::empty_state(message, None)
        } else {
            settings::preference_group(self.results.rows.iter().map(|entry| {
                interaction::scope(
                    entry.key,
                    app_row(entry, self.thumbnails.get(&entry.key).cloned(), working),
                )
            }))
        };
        // Only the list scrolls. Keep the search field alive through query replies.
        column![
            super::workspace::fixed_strip(header),
            interaction::scope(self.results.page, settings::preferences([results])),
        ]
        .spacing(8)
        .into()
    }

    fn pagination(&self, working: bool) -> Element<'_, Event> {
        let page = self.results.page;
        let previous = (!working && page > 0).then(|| Event::Page(page - 1));
        let next = (!working && self.results.has_next).then(|| Event::Page(page + 1));
        layout::actions([
            Button::new("Previous", previous)
                .height(ActionHeight::Compact)
                .view(),
            typography::label(format!("Page {}", u32::from(page) + 1), TextRole::Caption),
            Button::new("Next", next)
                .height(ActionHeight::Compact)
                .view(),
        ])
    }
}

fn app_row(
    entry: &AppRow,
    artwork: Option<image::Handle>,
    working: bool,
) -> Element<'_, Event> {
    layout::artwork_action_row(
        ArtworkRowSize::Standard,
        ArtworkActionRow {
            title: &entry.name,
            detail: None,
            artwork,
            subdued: false,
            action: RowAction {
                label: "Choose…",
                message: (!working).then_some(Event::Choose(entry.key)),
            },
            link: entry.customized.then_some(RowAction {
                label: "Restore",
                message: (!working).then_some(Event::Restore(entry.key)),
            }),
            utility: None,
        },
    )
}

fn issue_message(issue: AppIssue) -> &'static str {
    match issue {
        AppIssue::SelectionExpired => "Search again to refresh the app list.",
        AppIssue::PickerUnavailable => "Bring Lotus Settings to the front and try again.",
        AppIssue::ImportFailed => {
            "Lotus could not use that image. Choose a different image."
        }
    }
}
