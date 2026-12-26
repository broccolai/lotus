//! Navigation and content area for a desktop application.

mod chrome;
mod dock;
mod frame;
pub(crate) mod grain;
mod indicator;
mod window;

use chrome::frameless_workspace;
pub use chrome::{Chrome, ChromeEvent, WindowAction, window_actions_bounds};
pub use dock::Dock;
use iced::widget::{
    Id, Space, button, column, container, row, scrollable, stack, svg, tooltip,
};
use iced::{Color, Element, Fill, Padding, Theme};
pub use indicator::RailIndicator;
use lotus_framework_core::theme::metrics::{
    GAP, RAIL_TARGET, RAIL_WIDTH, UNIT, WORKSPACE_FRAME_INSET,
};
pub use window::{WindowRole, application, application_settings};

use crate::controls::{self, ButtonStyle};
use crate::icons::Icon;
use crate::{focus, popup, surfaces, theme};

const GLYPH_SIZE: f32 = 22.0;
const BRAND_SIZE: f32 = 24.0;

#[derive(Clone, Copy)]
enum RailState {
    Resting,
    Selected,
    Tracked,
    Accented,
}

/// Compose one desktop window around the active screen and its popup layer.
pub struct Window<'a, M> {
    frame: Frame<'a, M>,
    switchers: &'a [&'static str],
    application_focus_return: bool,
    corner_controls: bool,
}

enum Frame<'a, M> {
    Standalone,
    Sidebar {
        navigation: Element<'a, M>,
        width: f32,
        accent: theme::Rgb,
    },
    Workspace {
        navigation: Navigation<M>,
        chrome: &'a Chrome,
        on_chrome: fn(ChromeEvent) -> M,
    },
}

enum Navigation<M> {
    Rail(Rail<M>),
    Dock(Dock<M>),
}

impl<'a, M: Clone + 'a> Window<'a, M> {
    /// A standalone window with system decorations and no app rail.
    pub fn standalone() -> Self {
        Self {
            frame: Frame::Standalone,
            switchers: &[],
            application_focus_return: false,
            corner_controls: false,
        }
    }

    /// A standalone settings window with a full-height navigation column.
    /// Paint the paper and reading pane side by side, under a single popup host.
    pub fn sidebar(navigation: Element<'a, M>, width: f32, accent: theme::Rgb) -> Self {
        Self {
            frame: Frame::Sidebar {
                navigation,
                width,
                accent,
            },
            ..Self::standalone()
        }
    }

    /// The main app window with the shared rail and window controls.
    pub fn workspace(
        rail: Rail<M>,
        chrome: &'a Chrome,
        on_chrome: fn(ChromeEvent) -> M,
    ) -> Self {
        Self {
            frame: Frame::Workspace {
                navigation: Navigation::Rail(rail),
                chrome,
                on_chrome,
            },
            switchers: &[],
            application_focus_return: false,
            corner_controls: false,
        }
    }

    /// A frameless workspace with labeled destinations along its bottom edge.
    pub fn with_dock(
        dock: Dock<M>,
        chrome: &'a Chrome,
        on_chrome: fn(ChromeEvent) -> M,
    ) -> Self {
        Self {
            frame: Frame::Workspace {
                navigation: Navigation::Dock(dock),
                chrome,
                on_chrome,
            },
            switchers: &[],
            application_focus_return: false,
            corner_controls: false,
        }
    }

    /// Reveal window actions over the upper-right corner while keeping the page mounted.
    #[must_use]
    pub fn corner_controls(mut self) -> Self {
        self.corner_controls = true;
        self
    }

    /// Allow the listed rail controls to remain available when a popover is open.
    #[must_use]
    pub fn popup_switchers(mut self, ids: &'a [&'static str]) -> Self {
        self.switchers = ids;
        self
    }

    /// Let the app restore focus when a panel changes the active screen.
    #[must_use]
    pub fn application_focus_return(mut self) -> Self {
        self.application_focus_return = true;
        self
    }

    pub fn view(
        self,
        screen: Element<'a, M>,
        panel: Option<popup::Panel<'a, M>>,
        on_dismiss: impl Fn(popup::Dismiss) -> M + 'a,
    ) -> Element<'a, M> {
        self.view_with_panel_identity(screen, panel, move |event| on_dismiss(event.reason))
    }

    /// Carry the opening identity in dismissals so a panel session can reject
    /// a queued event from a closed or replaced panel.
    pub fn view_with_panel_identity(
        self,
        screen: Element<'a, M>,
        panel: Option<popup::Panel<'a, M>>,
        on_dismiss: impl Fn(popup::Dismissed) -> M + 'a,
    ) -> Element<'a, M> {
        let (body, mut options) = match self.frame {
            Frame::Sidebar {
                navigation,
                width,
                accent,
            } => {
                let ink = frame_ink(accent);
                let palette = iced::theme::Palette {
                    text: ink,
                    background: theme::color(accent),
                    primary: ink,
                    ..Theme::Light.palette()
                };
                let sidebar = container(iced::widget::themer(
                    Some(Theme::custom("Sidebar", palette)),
                    navigation,
                ))
                .width(width)
                .height(Fill)
                .style(move |_| container::Style::default().color(ink));
                let pane =
                    container(stack![grain::rounded(theme::WORKSPACE_RADIUS), screen])
                        .padding(Padding::from(WORKSPACE_FRAME_INSET).left(0))
                        .width(Fill)
                        .height(Fill);
                let body = stack![
                    frame::accent(width, theme::color(accent)),
                    grain::canvas(width),
                    row![sidebar, pane].height(Fill),
                ]
                .width(Fill)
                .height(Fill);
                (body.into(), popup::HostOptions::default())
            }
            Frame::Standalone => (theme::window(screen), popup::HostOptions::default()),
            Frame::Workspace {
                navigation,
                chrome,
                on_chrome,
            } => (
                frameless_workspace(
                    navigation,
                    screen,
                    chrome,
                    on_chrome,
                    self.corner_controls,
                ),
                popup::HostOptions::frameless(self.switchers),
            ),
        };
        if self.application_focus_return {
            options = options.application_focus_return();
        }
        popup::host_with_identity(body, panel, options, on_dismiss)
    }
}

/// The application's monochrome SVG mark doubles as its Home destination.
pub struct Brand<M> {
    id: &'static str,
    mark: svg::Handle,
    on_home: M,
}

impl<M> Brand<M> {
    pub fn new(id: impl Into<popup::Anchor>, mark: svg::Handle, on_home: M) -> Self {
        Self {
            id: id.into().name(),
            mark,
            on_home,
        }
    }

    /// Use a built-in symbol as the Home mark for a small desktop utility.
    pub fn from_icon(id: impl Into<popup::Anchor>, icon: Icon, on_home: M) -> Self {
        Self::new(id, icon.handle(), on_home)
    }
}

/// A rail destination or utility. Its ID can also anchor a popup.
pub struct RailItem<M> {
    id: &'static str,
    icon: Icon,
    label: String,
    selected: bool,
    accented: bool,
    indicator: Option<RailIndicator>,
    on_press: M,
}

impl<M> RailItem<M> {
    /// Use an ID that is unique within the window and stable across updates.
    pub fn new(
        id: impl Into<popup::Anchor>,
        icon: Icon,
        label: impl Into<String>,
        selected: bool,
        on_press: M,
    ) -> Self {
        Self {
            id: id.into().name(),
            icon,
            label: label.into(),
            selected,
            accented: false,
            indicator: None,
            on_press,
        }
    }

    /// Emphasize an available action without marking it as the selected destination.
    #[must_use]
    pub fn accent(mut self) -> Self {
        self.accented = true;
        self
    }

    /// Add passive status feedback without changing the item's hit target.
    #[must_use]
    pub fn indicator(mut self, indicator: Option<RailIndicator>) -> Self {
        self.indicator = indicator;
        self
    }
}

pub struct Rail<M> {
    brand: Brand<M>,
    destinations: Vec<RailItem<M>>,
    utilities: Vec<RailItem<M>>,
    home_selected: bool,
    on_canvas: bool,
    canvas: CanvasAppearance,
}

#[derive(Default)]
struct CanvasAppearance {
    grain: bool,
    paint: CanvasPaint,
}

#[derive(Clone, Copy, Default)]
enum CanvasPaint {
    #[default]
    Window,
    Frame(theme::Rgb),
}

pub(crate) fn frame_ink(accent: theme::Rgb) -> Color {
    if accent == lotus_framework_core::theme::BLOSSOM {
        Color::from_rgb8(85, 61, 70)
    } else {
        Color::from_rgb8(73, 34, 48)
    }
}

pub(crate) fn frame_paint(accent: Color, opacity: f32) -> Color {
    // Flatten the blush and ivory underpaint into one tint. At 52% window
    // opacity the wallpaper contributes 16%, without a second full-window layer.
    if accent == theme::color(lotus_framework_core::theme::BLOSSOM) {
        Color::from_rgb8(255, 187, 195).scale_alpha(1.0 - (1.0 - opacity) / 3.0)
    } else {
        accent.scale_alpha(0.62 + 0.38 * opacity)
    }
}

const RAIL_SELECTION_ALPHA: f32 = 0.30;

pub(crate) fn rail_destination(
    selected: bool,
    theme: &Theme,
    status: button::Status,
) -> button::Style {
    let state = if selected {
        RailState::Selected
    } else {
        RailState::Resting
    };
    button::Style {
        background: rail_background(state, status, theme.palette().text),
        ..controls::button_style(ButtonStyle::Selection(selected), theme, status)
    }
}

fn rail_background(
    state: RailState,
    status: button::Status,
    ink: Color,
) -> Option<iced::Background> {
    use button::Status::{Hovered, Pressed};
    // The tracked tile already paints the selection behind the button.
    let alpha = match (state, status) {
        (RailState::Tracked, Hovered) => 0.17,
        (RailState::Tracked, Pressed) => return Some(ink.scale_alpha(0.08).into()),
        (RailState::Selected, Hovered) => 0.42,
        (RailState::Selected, Pressed) => 0.22,
        (RailState::Selected, _) => RAIL_SELECTION_ALPHA,
        (RailState::Resting, Hovered) => 0.18,
        (RailState::Resting, Pressed) => 0.12,
        _ => return None,
    };
    Some(Color::WHITE.scale_alpha(alpha).into())
}

impl<M> Rail<M> {
    pub fn new(
        brand: Brand<M>,
        destinations: impl IntoIterator<Item = RailItem<M>>,
    ) -> Self {
        Self {
            brand,
            destinations: destinations.into_iter().collect(),
            utilities: Vec::new(),
            home_selected: false,
            on_canvas: false,
            canvas: CanvasAppearance::default(),
        }
    }

    /// Select the Home mark with the same treatment as other destinations.
    #[must_use]
    pub fn home_selected(mut self, selected: bool) -> Self {
        self.home_selected = selected;
        self
    }

    /// Share the translucent canvas with contextual page navigation.
    #[must_use]
    pub fn on_canvas(mut self) -> Self {
        self.on_canvas = true;
        self
    }

    /// Paint the exposed glass with the accent reserved by `theme::framed_appearance`.
    #[must_use]
    pub fn accent_frame(mut self, accent: theme::Rgb) -> Self {
        self.canvas.paint = CanvasPaint::Frame(accent);
        self
    }

    /// Add fine, stationary grain to the translucent rail and surrounding frame.
    #[must_use]
    pub fn canvas_grain(mut self) -> Self {
        self.canvas.grain = true;
        self
    }

    /// Keep utilities together at the bottom, in the order supplied by the app.
    #[must_use]
    pub fn utilities(mut self, utilities: impl IntoIterator<Item = RailItem<M>>) -> Self {
        self.utilities = utilities.into_iter().collect();
        self
    }
}

fn workspace<'a, M: Clone + 'a>(
    rail: Rail<M>,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    let content = container(content).width(Fill).height(Fill);
    let paint = rail.canvas.paint;
    let tint = match paint {
        CanvasPaint::Window => None,
        CanvasPaint::Frame(accent) => {
            let ink = frame_ink(accent);
            Some(ink)
        }
    };
    let width = RAIL_WIDTH;
    let grain = rail.canvas.grain.then(|| grain::canvas(width));
    let content: Element<'a, M> = row![rail_view(rail, tint), content].height(Fill).into();
    let content = if let Some(grain) = grain {
        stack![grain, content].width(Fill).height(Fill).into()
    } else {
        content
    };
    let content = container(content)
        .width(Fill)
        .height(Fill)
        .style(|theme: &Theme| container::Style::default().color(theme.palette().text));
    // The frame paints both surfaces side by side. A second window fill here
    // would compound the opacity and hide the desktop behind the rail.
    if let CanvasPaint::Frame(accent) = paint {
        let frame = frame::accent(width, theme::color(accent));
        stack![frame, content].width(Fill).height(Fill).into()
    } else {
        theme::window(content)
    }
}

fn rail_view<'a, M: Clone + 'a>(rail: Rail<M>, tint: Option<Color>) -> Element<'a, M> {
    let width = RAIL_WIDTH;
    let emphasized = rail.home_selected || !rail.on_canvas;
    let mark = svg(rail.brand.mark)
        .width(BRAND_SIZE)
        .height(BRAND_SIZE)
        .style(move |theme: &Theme, _| svg::Style {
            color: Some(if let Some(tint) = tint {
                tint
            } else if emphasized {
                theme.palette().primary
            } else {
                theme::MUTED_TEXT
            }),
        });
    let brand = rail_button(
        rail.brand.id,
        mark,
        "Home",
        if rail.home_selected && rail.on_canvas && tint.is_some() {
            RailState::Tracked
        } else if rail.home_selected {
            RailState::Selected
        } else {
            RailState::Resting
        },
        rail.brand.on_home,
        tint,
    );
    if rail.on_canvas {
        let selected = std::iter::once(rail.home_selected)
            .chain(rail.destinations.iter().map(|item| item.selected))
            .position(|active| active);
        let destinations = rail_column(
            [brand].into_iter().chain(
                rail.destinations
                    .into_iter()
                    .map(|item| rail_item(item, tint, tint.is_some())),
            ),
            width,
        );
        let destinations = indicator::track(destinations, selected, tint);
        let destinations = rail_scroll(destinations, width);
        let utilities = rail_column(
            rail.utilities
                .into_iter()
                .map(|item| rail_item(item, tint, false)),
            width,
        );
        return container(column![destinations, utilities].spacing(GAP))
            .padding([WORKSPACE_FRAME_INSET, 0.0])
            .width(width)
            .height(Fill)
            .into();
    }
    let brand = container(brand).center(RAIL_WIDTH);
    let mut rail_content = column![brand];
    if rail.destinations.is_empty() {
        rail_content = rail_content.push(Space::new().height(Fill));
    } else {
        rail_content = rail_content
            .push(divider())
            .push(rail_scroll(rail_items(rail.destinations, tint), width));
    }
    if !rail.utilities.is_empty() {
        rail_content = rail_content
            .push(divider())
            .push(rail_items(rail.utilities, tint));
    }
    container(rail_content.padding(Padding::ZERO.bottom(GAP + UNIT)))
        .width(RAIL_WIDTH)
        .height(Fill)
        .style(|_| container::Style::default().background(Color::WHITE.scale_alpha(0.055)))
        .into()
}

fn rail_items<'a, M: Clone + 'a>(
    items: Vec<RailItem<M>>,
    tint: Option<Color>,
) -> Element<'a, M> {
    rail_column(
        items.into_iter().map(|item| rail_item(item, tint, false)),
        RAIL_WIDTH,
    )
}

fn rail_column<'a, M: 'a>(
    items: impl IntoIterator<Item = Element<'a, M>>,
    width: f32,
) -> Element<'a, M> {
    column(items)
        .width(width)
        .align_x(iced::Center)
        .spacing(GAP)
        .into()
}

fn rail_scroll<'a, M: 'a>(items: Element<'a, M>, width: f32) -> Element<'a, M> {
    scrollable(items)
        .width(width)
        .height(Fill)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::hidden(),
        ))
        .into()
}

fn rail_item<'a, M: Clone + 'a>(
    item: RailItem<M>,
    tint: Option<Color>,
    tracked: bool,
) -> Element<'a, M> {
    let state = if item.selected && tracked {
        RailState::Tracked
    } else if item.selected {
        RailState::Selected
    } else if item.accented {
        RailState::Accented
    } else {
        RailState::Resting
    };
    let icon = item.icon.tinted(GLYPH_SIZE, move |theme| {
        if let Some(tint) = tint.filter(|_| !matches!(state, RailState::Accented)) {
            return tint;
        }
        if matches!(state, RailState::Resting) {
            theme::MUTED_TEXT
        } else {
            theme.palette().primary
        }
    });
    let icon = indicator::view(icon.into(), item.indicator);
    rail_button(item.id, icon, item.label, state, item.on_press, tint)
}

fn rail_button<'a, M: Clone + 'a>(
    id: &'static str,
    glyph: impl Into<Element<'a, M>>,
    label: impl Into<String>,
    state: RailState,
    message: M,
    tint: Option<Color>,
) -> Element<'a, M> {
    let selected = matches!(state, RailState::Selected | RailState::Tracked);
    let accented = matches!(state, RailState::Accented);
    let label = label.into();
    let content: Element<'a, M> = container(glyph).center(RAIL_TARGET).into();
    let control =
        button(content)
            .padding(0)
            .on_press(message.clone())
            .style(move |theme, status| {
                let mut style =
                    controls::button_style(ButtonStyle::Selection(selected), theme, status);
                if let Some(tint) = tint {
                    style.text_color = tint;
                    style.background = if accented {
                        style.text_color = theme.palette().primary;
                        Some(theme::chrome(theme).into())
                    } else {
                        rail_background(state, status, tint)
                    };
                }
                style
            });
    let outline = tint.map(|tint| {
        if accented {
            Color::WHITE
        } else {
            tint
        }
    });
    let action =
        focus::named_action_with_color(control.into(), message, Some(Id::new(id)), outline);
    surfaces::action_hint(action, label, tooltip::Position::Right)
}

fn divider<'a, M: 'a>() -> Element<'a, M> {
    let line = container(Space::new().width(BRAND_SIZE).height(1))
        .style(|_| container::Style::default().background(Color::WHITE.scale_alpha(0.14)));
    container(line)
        .center_x(RAIL_WIDTH)
        .center_y(GAP + UNIT)
        .into()
}
