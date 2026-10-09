use lotus_core::settings::WindowPickerStyle;
use lotus_core::window::{TrackedWindowKey, WindowInfo};
use lotus_ui::geometry::{
    DpiScale, NonZeroPhysicalSize, PhysicalRect, PhysicalUnsignedPoint, physical_rect,
};
use lotus_ui::icon::Icon;
use lotus_ui::theme::Theme;

mod entries;
mod presentation;

const PADDING_DIP: u32 = 4;
const GAP_DIP: u32 = 4;
const APP_WIDTH_DIP: u32 = 196;
const APP_ROW_DIP: u32 = 42;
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
        if !ordered
            .iter()
            .any(|existing: &WindowInfo| existing.key() == window.key())
        {
            ordered.push(window.clone());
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppMenuAction {
    Open,
    CustomizeIcon,
    TogglePin,
    Close,
    ForceClose,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerAction {
    Lock,
    Restart,
    ShutDown,
    Cancel,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PopupAction {
    System(SystemAction),
    Power(PowerAction),
    App {
        action: AppMenuAction,
        identity: String,
    },
    Activate(TrackedWindowKey),
    CloseWindow(TrackedWindowKey),
    OpenFileLocation(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PopupSymbol {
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

#[derive(Clone, Debug, Eq, PartialEq)]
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

enum PopupKind<Asset> {
    System,
    Power,
    FileLocation(String),
    App {
        identity: String,
        running_windows: usize,
        entries: Vec<AppEntry>,
    },
    Picker {
        style: WindowPickerStyle,
        entries: Vec<PickerWindow<Asset>>,
    },
}

struct AppEntry {
    action: AppMenuAction,
    label: &'static str,
    symbol: PopupSymbol,
}

impl<Asset: Clone> DockPopup<Asset> {
    pub fn system(dpi: u32) -> Option<Self> {
        Some(Self {
            scale: DpiScale::new(dpi)?,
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
        running_windows: usize,
        pinned: bool,
        pin_eligible: bool,
        shift_held: bool,
    ) -> Option<Self> {
        let open = AppEntry {
            action: AppMenuAction::Open,
            label: "Open",
            symbol: PopupSymbol::Open,
        };
        let pin = AppEntry {
            action: AppMenuAction::TogglePin,
            label: if pinned {
                "Unpin from Lotus"
            } else {
                "Pin to Lotus"
            },
            symbol: if pinned {
                PopupSymbol::Unpin
            } else {
                PopupSymbol::Pin
            },
        };
        let customize = AppEntry {
            action: AppMenuAction::CustomizeIcon,
            label: "Customize icon",
            symbol: PopupSymbol::Image,
        };
        let close = (running_windows != 0).then_some(AppEntry {
            action: if shift_held {
                AppMenuAction::ForceClose
            } else {
                AppMenuAction::Close
            },
            label: if shift_held {
                if running_windows == 1 {
                    "Force close"
                } else {
                    "Force close all windows"
                }
            } else if running_windows == 1 {
                "Close window"
            } else {
                "Close all windows"
            },
            symbol: PopupSymbol::Close,
        });
        Some(Self {
            scale: DpiScale::new(dpi)?,
            kind: PopupKind::App {
                identity,
                running_windows,
                entries: [
                    Some(open),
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

    pub fn power(dpi: u32) -> Option<Self> {
        Some(Self {
            scale: DpiScale::new(dpi)?,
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
            kind: PopupKind::FileLocation(path),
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
            kind: PopupKind::Picker { style, entries },
            hovered: None,
            selected: PopupSelection::Default,
            offset: 0,
            theme: Theme::default(),
        })
    }

    /// Retain the selected window and viewport across a refreshed picker snapshot.
    /// Returns whether queued input still addresses the same targets and viewport.
    /// Pointer highlights survive only when the targets still occupy the same positions.
    pub fn preserve_picker_state(&mut self, previous: &Self) -> bool {
        let (
            PopupKind::Picker { style, entries },
            PopupKind::Picker {
                style: previous_style,
                entries: previous_entries,
            },
        ) = (&self.kind, &previous.kind)
        else {
            return false;
        };
        let targets_unchanged = self.scale == previous.scale
            && style == previous_style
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

    pub fn set_dpi(&mut self, dpi: u32) -> bool {
        let Some(scale) = DpiScale::new(dpi) else {
            return false;
        };
        if self.scale == scale {
            return false;
        }
        self.scale = scale;
        true
    }

    pub fn set_shift_held(&mut self, shift_held: bool) -> bool {
        let PopupKind::App {
            running_windows,
            entries,
            ..
        } = &mut self.kind
        else {
            return false;
        };
        let Some(close) = entries.iter_mut().find(|entry| {
            matches!(
                entry.action,
                AppMenuAction::Close | AppMenuAction::ForceClose
            )
        }) else {
            return false;
        };
        let action = if shift_held {
            AppMenuAction::ForceClose
        } else {
            AppMenuAction::Close
        };
        let label = if shift_held {
            if *running_windows == 1 {
                "Force close"
            } else {
                "Force close all windows"
            }
        } else if *running_windows == 1 {
            "Close window"
        } else {
            "Close all windows"
        };
        if close.action == action && close.label == label {
            return false;
        }
        close.action = action;
        close.label = label;
        true
    }

    pub const fn picker_style(&self) -> Option<WindowPickerStyle> {
        match self.kind {
            PopupKind::Picker { style, .. } => Some(style),
            PopupKind::System
            | PopupKind::Power
            | PopupKind::FileLocation(_)
            | PopupKind::App { .. } => None,
        }
    }

    pub fn pointer_move(&mut self, x: i32, y: i32) -> bool {
        let hovered = self.entry_at(x, y);
        let changed = self.hovered != hovered || self.selected.index().is_some();
        self.hovered = hovered;
        self.selected = PopupSelection::Cleared;
        changed
    }

    pub fn pointer_left(&mut self) -> bool {
        self.hovered.take().is_some()
    }

    pub fn pointer_action(&self, x: i32, y: i32) -> Option<PopupAction> {
        let (index, close) = self.entry_at(x, y)?;
        let visual_index = index.checked_sub(self.offset)?;
        let entry = self.entries().into_iter().nth(visual_index)?;
        if close {
            entry.close.map(|_| match entry.action {
                PopupAction::Activate(window) => PopupAction::CloseWindow(window),
                ref action => action.clone(),
            })
        } else {
            Some(entry.action)
        }
    }

    pub fn selected_action(&self) -> Option<PopupAction> {
        let selected = self
            .selected
            .index()
            .or_else(|| self.hovered.map(|(index, _)| index))
            .or_else(|| {
                (matches!(self.selected, PopupSelection::Default)
                    && !matches!(self.kind, PopupKind::Power))
                .then_some(self.offset)
            })?;
        self.entries()
            .get(selected.checked_sub(self.offset)?)
            .map(|entry| entry.action.clone())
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
        let maximum = total.saturating_sub(visible);
        let next_offset = if next {
            self.offset.saturating_add(1).min(maximum)
        } else {
            self.offset.saturating_sub(1)
        };
        if next_offset == self.offset {
            return false;
        }
        self.offset = next_offset;
        self.hovered = None;
        self.selected = PopupSelection::Default;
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
        let diameter = self.scale.physical(28);
        let top = size.height().saturating_sub(diameter) / 2;
        [
            previous.then(|| (false, physical_rect(2, top, diameter, diameter))),
            next.then(|| {
                (
                    true,
                    physical_rect(
                        size.width().saturating_sub(diameter + 2),
                        top,
                        diameter,
                        diameter,
                    ),
                )
            }),
        ]
    }

    pub fn picker_previews(&self) -> Vec<(TrackedWindowKey, PhysicalRect)> {
        self.entries()
            .into_iter()
            .filter_map(|entry| match (entry.action, entry.preview) {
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

const fn power_entries() -> [(PowerAction, &'static str, PopupSymbol); 4] {
    [
        (PowerAction::Lock, "Lock", PopupSymbol::Lock),
        (PowerAction::Restart, "Restart", PopupSymbol::Restart),
        (PowerAction::ShutDown, "Shut down", PopupSymbol::Power),
        (PowerAction::Cancel, "Cancel", PopupSymbol::Close),
    ]
}
