use std::collections::HashMap;

use lotus_core::settings::WindowPickerStyle;
use lotus_core::window::{TrackedWindowKey, WindowInfo};
use lotus_ui::geometry::{
    DpiScale, NonZeroPhysicalSize, PhysicalRect, PhysicalUnsignedPoint, physical_rect,
};
use lotus_ui::icon::Icon;
use lotus_ui::theme::Theme;

mod controls;
pub use controls::{Control, VolumeAction};
mod entries;
mod presentation;
mod tray;

/// Distance from the visible dock edge to a popup, in physical pixels.
pub fn dock_gap(dpi: u32) -> i32 {
    DpiScale::from_system(dpi).physical_i32(6)
}

const NAVIGATION_SIDE_DIP: u32 = 40;
const ICON_DIP: u32 = 20;
const PADDING_DIP: u32 = 4;
const GAP_DIP: u32 = 4;
const MENU_WIDTH_DIP: u32 = 196;
const APP_WIDTH_DIP: u32 = 232;
const APP_ROW_DIP: u32 = 42;
pub const RECENT_PREFIX: &str = "Recent  ·  ";
pub const LABEL_SIZE_DIP: f32 = 13.5;
// One row height for the icon, both margins, and a trailing rounding inset.
pub const RECENT_TEXT_DIP: u32 = COMPACT_WIDTH_DIP - APP_ROW_DIP - 3 * PADDING_DIP;
const POWER_WIDTH_DIP: u32 = 220;
const POWER_ROW_DIP: u32 = 44;
const COMPACT_WIDTH_DIP: u32 = 320;
const COMPACT_ROW_DIP: u32 = 46;
const THUMBNAIL_CARD_WIDTH_DIP: u32 = 224;
const THUMBNAIL_CARD_HEIGHT_DIP: u32 = 164;
const THUMBNAIL_HEADER_DIP: u32 = 36;
const MAX_COMPACT_ROWS: usize = 6;
const MAX_THUMBNAIL_CARDS: usize = 3;

pub fn order_picker_windows(
    windows: &[WindowInfo],
    foreground: Option<TrackedWindowKey>,
    recent: &[TrackedWindowKey],
) -> Vec<WindowInfo> {
    picker_order(
        windows,
        foreground,
        recent,
        WindowInfo::clone,
        WindowInfo::key,
    )
}

pub fn order_picker_keys(
    windows: &[WindowInfo],
    foreground: Option<TrackedWindowKey>,
    recent: &[TrackedWindowKey],
) -> Vec<TrackedWindowKey> {
    picker_order(windows, foreground, recent, WindowInfo::key, |key| *key)
}

fn picker_order<T>(
    windows: &[WindowInfo],
    foreground: Option<TrackedWindowKey>,
    recent: &[TrackedWindowKey],
    project: impl Fn(&WindowInfo) -> T,
    key: impl Fn(&T) -> TrackedWindowKey,
) -> Vec<T> {
    let mut ordered = Vec::with_capacity(windows.len());
    for window in foreground
        .and_then(|key| windows.iter().find(|window| window.key() == key))
        .into_iter()
        .chain(
            recent
                .iter()
                .filter_map(|key| windows.iter().find(|window| window.key() == *key)),
        )
        .chain(windows.iter())
    {
        if !ordered.iter().any(|existing| key(existing) == window.key()) {
            ordered.push(project(window));
        }
    }
    ordered
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SystemAction {
    OpenSettings,
    RequestShutdown,
    QuitLotus,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppMenuAction {
    RestoreGroup(std::sync::Arc<[TrackedWindowKey]>),
    RestorePlacement(TrackedWindowKey),
    Open,
    Recent {
        generation: u64,
        index: usize,
    },
    CustomizeIcon,
    SetPinned(bool),
    Close {
        windows: std::sync::Arc<[TrackedWindowKey]>,
        force: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerAction {
    Lock,
    SignOut,
    Restart,
    ShutDown,
    Cancel,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PopupAction {
    System(SystemAction),
    Power(PowerAction),
    Control(Control),
    App {
        action: AppMenuAction,
        identity: String,
    },
    Tray {
        token: u64,
        icon_bounds: PhysicalRect,
        gesture: TrayGesture,
    },
    Activate(TrackedWindowKey),
    CloseWindow(TrackedWindowKey),
    OpenFileLocation(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PopupSymbol {
    Volume,
    Muted,
    Mixer,
    Power,
    Lock,
    Restart,
    Settings,
    Quit,
    Open,
    Image,
    Pin,
    Unpin,
    Close,
    Previous,
    Next,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PickerWindow<Asset> {
    pub key: TrackedWindowKey,
    pub title: String,
    pub icon: Icon<Asset>,
    pub active: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PopupIcon<Asset> {
    Symbol(PopupSymbol),
    Artwork(Icon<Asset>),
}

#[derive(Clone, Eq, PartialEq)]
pub struct PopupEntry<Asset> {
    pub action: PopupAction,
    pub label: String,
    pub icon: PopupIcon<Asset>,
    pub bounds: PhysicalRect,
    pub preview: Option<PhysicalRect>,
    pub close: Option<PhysicalRect>,
    pub active: bool,
    pub highlighted: bool,
    pub close_highlighted: bool,
}

pub struct DockPopup<Asset> {
    scale: DpiScale,
    viewport: Option<NonZeroPhysicalSize>,
    kind: PopupKind<Asset>,
    hovered: Option<(usize, bool)>,
    selected: PopupSelection,
    offset: usize,
    theme: Theme,
}

#[derive(Clone, Copy)]
enum PopupSelection {
    Default,
    Explicit(usize),
    Cleared,
}

impl PopupSelection {
    const fn index(self) -> Option<usize> {
        match self {
            Self::Explicit(index) => Some(index),
            Self::Default | Self::Cleared => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayGesture {
    Click { screen_x: i32, screen_y: i32 },
    RightClick { screen_x: i32, screen_y: i32 },
    Select,
    ShortcutMenu,
}

pub struct TrayItem<Asset> {
    pub token: u64,
    pub title: String,
    pub icon: Icon<Asset>,
}

enum PopupKind<Asset> {
    Tray(Vec<TrayItem<Asset>>),
    Controls(controls::Panel),
    System,
    Power,
    FileLocation(String),
    App {
        identity: String,
        entries: Vec<AppEntry>,
    },
    Picker {
        style: WindowPickerStyle,
        entries: Vec<PickerWindow<Asset>>,
        area: Option<NonZeroPhysicalSize>,
    },
}

fn close_label(count: usize, force: bool) -> &'static str {
    match (force, count) {
        (false, 1) => "Close window",
        (false, _) => "Close all windows",
        (true, 1) => "Force close",
        (true, _) => "Force close all windows",
    }
}

struct AppEntry {
    action: AppMenuAction,
    label: String,
    symbol: PopupSymbol,
}

impl<Asset: Clone> DockPopup<Asset> {
    pub fn system(dpi: u32) -> Option<Self> {
        Some(Self {
            scale: DpiScale::new(dpi)?,
            viewport: None,
            kind: PopupKind::System,
            hovered: None,
            selected: PopupSelection::Default,
            offset: 0,
            theme: Theme::default(),
        })
    }

    pub fn app(
        dpi: u32,
        identity: String,
        windows: std::sync::Arc<[TrackedWindowKey]>,
        pinned: bool,
        pin_eligible: bool,
        shift_held: bool,
        restore: Option<AppMenuAction>,
    ) -> Option<Self> {
        let open = AppEntry {
            action: AppMenuAction::Open,
            label: "Open".into(),
            symbol: PopupSymbol::Open,
        };
        let pin = AppEntry {
            action: AppMenuAction::SetPinned(!pinned),
            label: if pinned {
                "Unpin from Lotus"
            } else {
                "Pin to Lotus"
            }
            .into(),
            symbol: if pinned {
                PopupSymbol::Unpin
            } else {
                PopupSymbol::Pin
            },
        };
        let customize = AppEntry {
            action: AppMenuAction::CustomizeIcon,
            label: "Customize icon".into(),
            symbol: PopupSymbol::Image,
        };
        let close = (!windows.is_empty()).then(|| AppEntry {
            label: close_label(windows.len(), shift_held).into(),
            action: AppMenuAction::Close {
                windows,
                force: shift_held,
            },
            symbol: PopupSymbol::Close,
        });
        Some(Self {
            scale: DpiScale::new(dpi)?,
            viewport: None,
            kind: PopupKind::App {
                identity,
                entries: [
                    Some(open),
                    restore.map(|action| AppEntry {
                        label: if matches!(action, AppMenuAction::RestoreGroup(_)) {
                            "Restore all"
                        } else {
                            "Restore to previous display"
                        }
                        .into(),
                        action,
                        symbol: PopupSymbol::Open,
                    }),
                    Some(customize),
                    pin_eligible.then_some(pin),
                    close,
                ]
                .into_iter()
                .flatten()
                .collect(),
            },
            hovered: None,
            selected: PopupSelection::Default,
            offset: 0,
            theme: Theme::default(),
        })
    }

    /// Grow upward from the dock, keeping the original commands at the bottom.
    /// Enter must never default to opening a document when a reply arrives.
    pub fn prepend_recent(&mut self, generation: u64, rows: &[(usize, String)]) {
        let PopupKind::App { entries, .. } = &mut self.kind else {
            return;
        };
        self.selected = match self.selected {
            PopupSelection::Default => PopupSelection::Explicit(rows.len()),
            PopupSelection::Explicit(i) => PopupSelection::Explicit(i + rows.len()),
            PopupSelection::Cleared => PopupSelection::Cleared,
        };
        self.hovered = None;
        entries.splice(
            0..0,
            rows.iter().map(|(index, name)| AppEntry {
                action: AppMenuAction::Recent {
                    generation,
                    index: *index,
                },
                label: format!("{RECENT_PREFIX}{name}"),
                symbol: PopupSymbol::Open,
            }),
        );
    }

    pub fn clear_recent(&mut self) -> bool {
        if let PopupKind::App { entries, .. } = &mut self.kind {
            let previous = entries.len();
            entries.retain(|entry| !matches!(entry.action, AppMenuAction::Recent { .. }));
            return entries.len() != previous;
        }
        false
    }

    pub fn power(dpi: u32) -> Option<Self> {
        Some(Self {
            scale: DpiScale::new(dpi)?,
            viewport: None,
            kind: PopupKind::Power,
            hovered: None,
            selected: PopupSelection::Default,
            offset: 0,
            theme: Theme::default(),
        })
    }

    pub fn file_location(dpi: u32, path: String) -> Option<Self> {
        Some(Self {
            scale: DpiScale::new(dpi)?,
            viewport: None,
            kind: PopupKind::FileLocation(path),
            hovered: None,
            selected: PopupSelection::Default,
            offset: 0,
            theme: Theme::default(),
        })
    }

    pub fn tray(dpi: u32, items: Vec<TrayItem<Asset>>) -> Option<Self> {
        Some(Self {
            scale: DpiScale::new(dpi)?,
            viewport: None,
            kind: PopupKind::Tray(items),
            hovered: None,
            selected: PopupSelection::Default,
            offset: 0,
            theme: Theme::default(),
        })
    }

    pub fn picker(
        dpi: u32,
        style: WindowPickerStyle,
        entries: Vec<PickerWindow<Asset>>,
    ) -> Option<Self> {
        (!entries.is_empty()).then_some(Self {
            scale: DpiScale::new(dpi)?,
            viewport: None,
            kind: PopupKind::Picker {
                style,
                entries,
                area: None,
            },
            hovered: None,
            // Enter and the first arrow both start from the visibly focused member.
            selected: PopupSelection::Explicit(0),
            offset: 0,
            theme: Theme::default(),
        })
    }

    /// Retain the selected window and viewport across a refreshed picker snapshot.
    /// Returns whether queued input still addresses the same targets and viewport.
    /// Pointer highlights survive only when the targets still occupy the same positions.
    pub fn preserve_picker_state(&mut self, previous: &Self) -> bool {
        let (
            PopupKind::Picker {
                style,
                entries,
                area,
            },
            PopupKind::Picker {
                style: previous_style,
                entries: previous_entries,
                area: previous_area,
            },
        ) = (&mut self.kind, &previous.kind)
        else {
            return false;
        };
        *area = *previous_area;
        // Recency seeds each opening. Keep surviving cards in session order while
        // refreshing their contents, then append newcomers in incoming MRU order.
        let positions: HashMap<_, _> = previous_entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.key, index))
            .collect();
        entries
            .sort_by_key(|entry| positions.get(&entry.key).copied().unwrap_or(usize::MAX));
        let targets_unchanged = self.scale == previous.scale
            && *style == *previous_style
            && entries
                .iter()
                .map(|entry| entry.key)
                .eq(previous_entries.iter().map(|entry| entry.key));
        self.selected = match previous.selected {
            PopupSelection::Explicit(index) => previous_entries
                .get(index)
                .and_then(|selected| {
                    entries.iter().position(|entry| entry.key == selected.key)
                })
                .map_or(PopupSelection::Cleared, PopupSelection::Explicit),
            PopupSelection::Default | PopupSelection::Cleared => previous.selected,
        };
        self.offset = previous_entries
            .get(previous.offset)
            .and_then(|first| entries.iter().position(|entry| entry.key == first.key))
            .unwrap_or(previous.offset);
        let (visible, total) = self
            .picker_extent()
            .expect("both scenes are window pickers");
        self.offset = self.offset.min(total.saturating_sub(visible));
        self.keep_selection_visible();
        let input_unchanged = targets_unchanged && self.offset == previous.offset;
        self.hovered = input_unchanged.then_some(previous.hovered).flatten();
        input_unchanged
    }

    pub const fn dpi(&self) -> u32 {
        self.scale.dpi()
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

    pub fn layout_for_display(
        &mut self,
        scale: DpiScale,
        work_area: NonZeroPhysicalSize,
    ) -> NonZeroPhysicalSize {
        let mut changed = self.scale != scale;
        self.scale = scale;
        if let PopupKind::Picker { area, .. } = &mut self.kind {
            changed |= *area != Some(work_area);
            *area = Some(work_area);
        }
        if changed {
            self.reflow();
        }
        self.desired_size()
    }

    fn reflow(&mut self) {
        self.hovered = None;
        if let Some((visible, total)) = self.picker_extent() {
            self.offset = self.offset.min(self.maximum_offset(visible, total));
            self.keep_selection_visible();
        }
    }

    pub fn set_shift_held(&mut self, shift_held: bool) -> bool {
        let PopupKind::App { entries, .. } = &mut self.kind else {
            return false;
        };
        for entry in entries {
            if let AppMenuAction::Close { windows, force } = &mut entry.action {
                if *force == shift_held {
                    return false;
                }
                *force = shift_held;
                entry.label = close_label(windows.len(), shift_held).into();
                return true;
            }
        }
        false
    }

    pub const fn picker_style(&self) -> Option<WindowPickerStyle> {
        match self.kind {
            PopupKind::Picker { style, .. } => Some(style),
            PopupKind::Tray(_)
            | PopupKind::Controls(_)
            | PopupKind::System
            | PopupKind::Power
            | PopupKind::FileLocation(_)
            | PopupKind::App { .. } => None,
        }
    }

    pub fn pointer_move(&mut self, x: i32, y: i32) -> bool {
        let hovered = self.entry_at(x, y).map(|hit| (hit.index, hit.close));
        let changed = self.hovered != hovered || self.selected.index().is_some();
        self.hovered = hovered;
        self.selected = PopupSelection::Cleared;
        changed
    }

    pub fn pointer_left(&mut self) -> bool {
        self.hovered.take().is_some()
    }

    pub fn tray_token_at(&self, x: i32, y: i32) -> Option<u64> {
        if !matches!(self.kind, PopupKind::Tray(_)) {
            return None;
        }
        match self.pointer_action(x, y)? {
            PopupAction::Tray { token, .. } => Some(token),
            _ => None,
        }
    }

    pub fn pointer_action(&self, x: i32, y: i32) -> Option<PopupAction> {
        let hit = self.entry_at(x, y)?;
        // A refreshed card may put its close region under a stationary cursor.
        // Do not close a window before the control has appeared.
        if hit.close && !self.highlighted(hit.index) {
            return None;
        }
        Some(match hit.action {
            PopupAction::Activate(window) if hit.close => PopupAction::CloseWindow(window),
            action => action,
        })
    }

    pub fn selected_action(&self) -> Option<PopupAction> {
        let selected = self
            .selected
            .index()
            .or_else(|| self.hovered.map(|(index, _)| index))
            .or_else(|| {
                (matches!(self.selected, PopupSelection::Default)
                    && !matches!(self.kind, PopupKind::Power | PopupKind::Controls(_)))
                .then_some(self.offset)
            })?;
        self.visible_entries()
            .find_map(|(index, entry)| (index == selected).then_some(entry.action))
    }

    pub fn move_selection(&mut self, next: bool) -> bool {
        let count = self.entry_count();
        if count == 0 {
            return false;
        }
        let selected = self
            .selected
            .index()
            .or_else(|| self.hovered.map(|(index, _)| index))
            .map_or_else(
                || {
                    if next {
                        self.offset
                    } else {
                        count - 1
                    }
                },
                |selected| {
                    if next {
                        (selected + 1) % count
                    } else {
                        selected.checked_sub(1).unwrap_or(count - 1)
                    }
                },
            );
        self.selected = PopupSelection::Explicit(selected);
        self.hovered = None;
        self.keep_selection_visible();
        true
    }

    pub fn scroll(&mut self, next: bool) -> bool {
        let Some((visible, total)) = self.picker_extent() else {
            return false;
        };
        let maximum = self.maximum_offset(visible, total);
        let step = self.scroll_step();
        let next_offset = if next {
            self.offset.saturating_add(step).min(maximum)
        } else {
            self.offset.saturating_sub(step)
        };
        if next_offset == self.offset {
            return false;
        }
        self.offset = next_offset;
        self.hovered = None;
        self.selected = if matches!(self.kind, PopupKind::Picker { .. }) {
            PopupSelection::Explicit(next_offset)
        } else {
            PopupSelection::Default
        };
        true
    }

    pub fn pointer_scroll(&mut self, x: i32, y: i32) -> bool {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
            return false;
        };
        self.navigation_at(PhysicalUnsignedPoint::new(x, y))
            .is_some_and(|next| self.scroll(next))
    }

    fn navigation_at(&self, point: PhysicalUnsignedPoint) -> Option<bool> {
        self.navigation_buttons()
            .into_iter()
            .flatten()
            .find_map(|(next, bounds)| bounds.contains(point).then_some(next))
    }

    fn navigation_buttons(&self) -> [Option<(bool, PhysicalRect)>; 2] {
        let Some((previous, next)) = self.picker_navigation() else {
            return [None, None];
        };
        let size = self.desired_size();
        let edge = self.scale.physical(28);
        let top = size.height().saturating_sub(edge) / 2;
        let margin = self
            .scale
            .physical(NAVIGATION_SIDE_DIP)
            .saturating_sub(edge)
            / 2;
        [
            previous.then(|| (false, physical_rect(margin, top, edge, edge))),
            next.then(|| {
                (
                    true,
                    physical_rect(
                        size.width().saturating_sub(edge + margin),
                        top,
                        edge,
                        edge,
                    ),
                )
            }),
        ]
    }

    pub fn picker_previews(&self) -> Vec<(TrackedWindowKey, PhysicalRect)> {
        self.visible_entries()
            .filter_map(|(_, entry)| match (entry.action, entry.preview) {
                (PopupAction::Activate(window), Some(preview)) => Some((window, preview)),
                _ => None,
            })
            .collect()
    }

    pub fn picker_navigation(&self) -> Option<(bool, bool)> {
        let (visible, total) = self.picker_extent()?;
        Some((
            self.offset != 0,
            self.offset.saturating_add(visible) < total,
        ))
    }
}

const fn system_entries() -> [(SystemAction, &'static str, PopupSymbol); 3] {
    [
        (SystemAction::RequestShutdown, "Power", PopupSymbol::Power),
        (
            SystemAction::OpenSettings,
            "Settings",
            PopupSymbol::Settings,
        ),
        (SystemAction::QuitLotus, "Quit Lotus", PopupSymbol::Quit),
    ]
}

const fn power_entries() -> [(PowerAction, &'static str, PopupSymbol); 5] {
    [
        (PowerAction::Lock, "Lock", PopupSymbol::Lock),
        (PowerAction::SignOut, "Sign out", PopupSymbol::Quit),
        (PowerAction::Restart, "Restart", PopupSymbol::Restart),
        (PowerAction::ShutDown, "Shut down", PopupSymbol::Power),
        (PowerAction::Cancel, "Cancel", PopupSymbol::Close),
    ]
}
