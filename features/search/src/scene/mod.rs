use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use lotus_ui::geometry::NonZeroPhysicalSize;
use lotus_ui::icon::Icon;
use lotus_ui::motion::Motion;
use lotus_ui::theme::Theme;

use crate::controller::{QueryCursor, SearchMode};

mod layout;
mod presentation;

pub use layout::{LauncherLayout, LauncherSize, PixelRect};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LauncherResultKind {
    Application,
    File,
    Command,
    Calculator,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LauncherResult<Asset> {
    pub title: String,
    pub icon: Option<Icon<Asset>>,
    pub kind: LauncherResultKind,
}

impl<Asset> LauncherResult<Asset> {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            icon: None,
            kind: LauncherResultKind::Application,
        }
    }

    pub fn with_icon(title: impl Into<String>, icon: Icon<Asset>) -> Self {
        Self {
            title: title.into(),
            icon: Some(icon),
            kind: LauncherResultKind::Application,
        }
    }

    pub fn command(title: impl Into<String>, icon: Icon<Asset>) -> Self {
        Self {
            title: title.into(),
            icon: Some(icon),
            kind: LauncherResultKind::Command,
        }
    }

    pub fn calculator(title: impl Into<String>, icon: Icon<Asset>) -> Self {
        Self {
            title: title.into(),
            icon: Some(icon),
            kind: LauncherResultKind::Calculator,
        }
    }

    pub fn initial(&self) -> String {
        self.title.chars().next().map_or_else(
            || "?".to_owned(),
            |character| character.to_uppercase().collect(),
        )
    }
}

#[derive(Debug, PartialEq)]
pub struct LauncherScene<Asset> {
    dpi: NonZeroU32,
    available_size: Option<NonZeroPhysicalSize>,
    query: String,
    query_cursor: QueryCursor,
    mode: SearchMode,
    results: Vec<LauncherResult<Asset>>,
    selected: Option<usize>,
    hovered: Option<usize>,
    pressed: Option<usize>,
    first_visible_result: usize,
    total_results: usize,
    footer_time: String,
    results_offset: f32,
    footer_offset: f32,
    theme: Theme,
}

impl<Asset> LauncherScene<Asset> {
    pub fn new(
        dpi: u32,
        query: impl Into<String>,
        mode: SearchMode,
        results: Vec<LauncherResult<Asset>>,
        selected: Option<usize>,
    ) -> Option<Self> {
        let dpi = NonZeroU32::new(dpi)?;
        let selected = selected.filter(|index| *index < results.len());
        let query = query.into();
        let query_cursor = QueryCursor {
            position: query.chars().count(),
            selection: None,
        };
        let total_results = results.len();
        Some(Self {
            dpi,
            available_size: None,
            query,
            query_cursor,
            mode,
            results,
            selected,
            hovered: None,
            pressed: None,
            first_visible_result: 0,
            total_results,
            footer_time: String::new(),
            results_offset: 0.0,
            footer_offset: 0.0,
            theme: Theme::default(),
        })
    }

    pub const fn dpi(&self) -> u32 {
        self.dpi.get()
    }

    pub fn set_available_size(&mut self, size: Option<NonZeroPhysicalSize>) {
        if self.available_size != size {
            self.available_size = size;
            self.pressed = None;
            self.hovered = None;
        }
    }

    pub const fn theme(&self) -> &Theme {
        &self.theme
    }

    pub fn set_theme(&mut self, theme: Theme) -> bool {
        if self.theme == theme {
            return false;
        }
        self.theme = theme;
        true
    }

    pub fn set_dpi(&mut self, dpi: u32) -> bool {
        let Some(dpi) = NonZeroU32::new(dpi) else {
            return false;
        };
        self.pressed = None;
        self.dpi = dpi;
        true
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn set_query_cursor(&mut self, cursor: QueryCursor) {
        self.query_cursor = cursor;
    }

    pub fn display_query(&self) -> &str {
        if self.mode == SearchMode::Commands {
            self.query
                .trim_start()
                .strip_prefix('>')
                .map_or(&self.query, str::trim_start)
        } else {
            &self.query
        }
    }

    fn display_cursor(&self) -> QueryCursor {
        let hidden = self.query[..self.query.len() - self.display_query().len()]
            .chars()
            .count();
        QueryCursor {
            position: self.query_cursor.position.saturating_sub(hidden),
            selection: self
                .query_cursor
                .selection
                .as_ref()
                .map(|range| {
                    range.start.saturating_sub(hidden)..range.end.saturating_sub(hidden)
                })
                .filter(|range| !range.is_empty()),
        }
    }

    pub const fn mode(&self) -> SearchMode {
        self.mode
    }

    pub fn results(&self) -> &[LauncherResult<Asset>] {
        &self.results
    }

    /// Hydration changes pixels only. Keep hover, selection, scroll and motion intact.
    pub fn set_application_icon(&mut self, index: usize, icon: Icon<Asset>) {
        if let Some(row) = self.results.get_mut(index)
            && row.kind == LauncherResultKind::Application
        {
            row.icon = Some(icon);
        }
    }

    pub fn is_command_mode(&self) -> bool {
        self.mode == SearchMode::Commands
    }

    pub fn is_calculator_mode(&self) -> bool {
        self.mode == SearchMode::Calculator
    }

    pub const fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn set_selected(&mut self, selected: Option<usize>) -> bool {
        let selected = selected.filter(|&index| index < self.results.len());
        if self.selected == selected {
            return false;
        }
        self.selected = selected;
        self.hovered = None;
        true
    }

    pub const fn hovered(&self) -> Option<usize> {
        self.hovered
    }

    pub fn footer_time(&self) -> &str {
        &self.footer_time
    }

    pub fn set_footer_time(&mut self, footer_time: impl Into<String>) -> bool {
        let footer_time = footer_time.into();
        if self.footer_time == footer_time {
            return false;
        }
        self.footer_time = footer_time;
        true
    }

    pub fn press_result(&mut self, row: Option<usize>) {
        self.pressed = row.filter(|&index| index < self.results.len());
    }

    pub fn release_result(&mut self, row: Option<usize>) -> Option<usize> {
        self.pressed.take().filter(|&pressed| Some(pressed) == row)
    }

    pub fn set_hovered(&mut self, hovered: Option<usize>) -> bool {
        let hovered = hovered.filter(|index| *index < self.results.len());
        if self.hovered == hovered {
            return false;
        }
        self.hovered = hovered;
        true
    }

    pub fn set_result_viewport(&mut self, first_visible: usize, total_results: usize) {
        self.total_results = total_results.max(self.results.len());
        self.first_visible_result =
            first_visible.min(self.total_results.saturating_sub(self.results.len()));
    }

    fn slots(&self) -> f32 {
        f32::from(u16::try_from(self.results.len().max(1)).unwrap_or(u16::MAX))
    }
}

/// Lives across scene rebuilds, for one visible Search session.
pub struct SearchPresentation {
    entry: Motion,
    slots: Motion,
}

impl SearchPresentation {
    pub fn new<Asset>(scene: &LauncherScene<Asset>) -> Self {
        Self {
            entry: Motion::new(0.0, Duration::from_millis(140)),
            slots: Motion::new(scene.slots(), Duration::from_millis(120)),
        }
    }

    pub fn sample<Asset>(
        &mut self,
        scene: &mut LauncherScene<Asset>,
        now: Instant,
        reduced_motion: impl FnOnce() -> bool,
    ) -> LauncherPresentation {
        let slots = scene.slots();
        if self.entry.target() < 1.0 || (slots - self.slots.target()).abs() > 0.0 {
            let reduced = reduced_motion();
            self.entry.retarget(1.0, now, reduced);
            self.slots.retarget(slots, now, reduced);
        }

        // Keep the editable field, hit rectangles and selection fixed. Resize
        // the window immediately and let only the footer follow the row count.
        let remaining = 1.0 - self.entry.sample(now);
        scene.results_offset = 3.0 * remaining;
        let delta = self.slots.sample(now) - slots;
        // Compress large jumps without holding the footer at a hard limit.
        let follow = 4.0 * delta / (1.0 + delta.abs());
        scene.footer_offset = scene.results_offset + follow * (1.0 - remaining);
        LauncherPresentation {
            opacity: 1.0 - 0.24 * remaining,
            animating: self.entry.animating(now) || self.slots.animating(now),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LauncherPresentation {
    pub opacity: f32,
    pub animating: bool,
}
