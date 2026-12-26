//! Settings geometry shared by standalone windows and in-app workspaces.

use iced::widget::{Space, button, canvas, column, container, row};
use iced::{Border, Center, Color, Element, Fill, Padding, Theme};
use lotus_framework_core::theme::metrics::{
    CONTROL, GAP, LARGE_CONTROL, PANEL_RADIUS, SECTION_GAP, SMALL_RADIUS, UNIT,
    WORKSPACE_FRAME_INSET,
};

use crate::controls::{self, ActionWidth, ButtonStyle};
use crate::fields::NUMBER_WIDTH;
use crate::icons::Icon;
use crate::motion::Indicator;
use crate::workspace::{Pane, Sidebar, SidebarSize};
use crate::{layout, popup, theme, typography, workspace};

const LABEL_WIDTH: f32 = 112.0;
const SECTION_SPACING: f32 = theme::INSET + GAP;
const PAGE_WIDTH: f32 = 640.0;
const CONTROL_COLUMN_WIDTH: f32 = 264.0;
const PALETTE_SAMPLE_HEIGHT: f32 = 88.0;
const PREFERENCE_WIDTH: f32 = CONTROL_COLUMN_WIDTH + GAP + NUMBER_WIDTH;
const PALETTE_CARD_INSET: f32 = GAP + UNIT;
/// Settings can appear inside the app rail or in a dedicated window.
#[derive(Clone, Copy)]
pub enum Placement<'a> {
    Embedded,
    Dock,
    /// Contextual links share the canvas of a desktop's icon rail.
    CompactRail,
    /// Keep contextual links inside a single rounded workspace beside the main rail.
    Inspector,
    /// Contextual links and the reading pane share a tinted, textured backing.
    BackedRail {
        heading: &'a str,
        tint: Color,
    },
    /// A backed rail whose contextual links need contrasting ink on a light canvas.
    BackedRailWithInk {
        heading: &'a str,
        tint: Color,
        ink: Color,
    },
    Standalone {
        heading: &'a str,
    },
}

pub use crate::workspace::Destination;

/// A desktop settings sidebar with an icon and a stable focus ID for each destination.
pub fn inspector<'a, M: Clone + 'a>(
    destinations: impl IntoIterator<Item = (Icon, Destination<'a, M>)>,
    page: Element<'a, M>,
) -> Element<'a, M> {
    let links = destinations
        .into_iter()
        .map(|(icon, destination)| destination.icon_control(icon));
    workspace::reading_pane(workspace::inspector(
        layout::scroll(column(links).spacing(UNIT), None),
        page,
        184.0,
    ))
}

/// Lay out Settings navigation and the active page inside the window's workspace.
pub fn screen<'a, M: Clone + 'a>(
    placement: Placement<'_>,
    destinations: impl IntoIterator<Item = Destination<'a, M>>,
    page: Element<'a, M>,
) -> Element<'a, M> {
    let navigation = destinations.into_iter().map(|item| match placement {
        Placement::CompactRail | Placement::Inspector | Placement::BackedRail { .. } => {
            item.canvas_control()
        }
        Placement::BackedRailWithInk { ink, .. } => item.canvas_control_with_ink(ink),
        _ => item.control(LARGE_CONTROL),
    });
    match placement {
        Placement::Embedded => desktop_workspace(navigation, page, SidebarSize::Standard),
        Placement::Dock => desktop_workspace(navigation, page, SidebarSize::Compact),
        Placement::Inspector => workspace::reading_pane(workspace::inspector(
            layout::scroll(column(navigation).spacing(GAP), None),
            page,
            160.0,
        )),
        Placement::CompactRail => {
            workspace::reading_navigation(navigation, Pane::split_page(page))
        }
        Placement::BackedRail { heading, tint } => workspace::backed_reading_navigation(
            heading,
            navigation,
            Pane::split_page(page),
            tint,
            None,
        ),
        Placement::BackedRailWithInk { heading, tint, ink } => {
            workspace::backed_reading_navigation(
                heading,
                navigation,
                Pane::split_page(page),
                tint,
                Some(ink),
            )
        }
        Placement::Standalone { heading } => workspace(heading, navigation, page),
    }
}

fn workspace<'a, M: 'a>(
    heading: impl Into<String>,
    navigation: impl IntoIterator<Item = Element<'a, M>>,
    body: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    let mut navigation = navigation.into_iter().peekable();
    let heading = theme::heading(heading);
    let main = if navigation.peek().is_none() {
        let content = column![heading, body.into()].spacing(theme::INSET);
        workspace::full_width(Pane::page(content))
    } else {
        let links = layout::scrollable_area(column(navigation).spacing(4));
        workspace::split_with_sidebar(
            Sidebar::navigation(column![heading, links].spacing(SECTION_GAP)),
            Pane::page(body),
            SidebarSize::Compact,
        )
    };
    container(main)
        .padding(Padding::ZERO.top(WORKSPACE_FRAME_INSET))
        .into()
}

/// Settings within an app that already has a desktop rail and workspace top inset.
fn desktop_workspace<'a, M: 'a>(
    navigation: impl IntoIterator<Item = Element<'a, M>>,
    body: impl Into<Element<'a, M>>,
    sidebar: SidebarSize,
) -> Element<'a, M> {
    let mut navigation = navigation.into_iter().peekable();
    if navigation.peek().is_none() {
        workspace::full_width(Pane::page(body))
    } else {
        workspace::split_with_sidebar(
            workspace::navigation_sidebar(navigation),
            Pane::split_page(body),
            sidebar,
        )
    }
}

pub fn page<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    // Keep the leading room for aligned action frames inside the scroll clip.
    let content = container(content)
        .padding(Padding::ZERO.left(GAP))
        .width(Fill)
        .max_width(PAGE_WIDTH);
    let content = container(content).width(Fill);
    container(layout::with_scroll_hint(
        layout::scroll(content, None),
        layout::ScrollSurface::Pane,
    ))
    .padding(Padding::ZERO.left(-GAP))
    .width(Fill)
    .height(Fill)
    .into()
}

/// Give the active settings page a heading inside the main pane.
pub fn titled_page<'a, M: 'a>(
    title: impl Into<String>,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    with_title(title, page(content))
}

pub struct ApplyActions<M> {
    pub apply: Option<M>,
    pub revert: Option<M>,
    pub restart_required: bool,
}

/// Confirm closing a settings window that has unapplied changes.
pub fn discard_changes<'a, M: Clone + 'a>(
    return_to: &'static str,
    keep_editing: M,
    discard: M,
) -> popup::Panel<'a, M> {
    popup::confirmation(
        return_to,
        popup::Confirmation {
            title: "Discard settings changes?",
            detail: "Your unapplied changes will be lost if you close Settings.",
            action: "Discard changes",
        },
        keep_editing,
        discard,
    )
}

/// A titled settings page whose Apply and Revert actions stay below the scroll area.
pub fn draft_page<'a, M: Clone + 'a>(
    title: impl Into<String>,
    content: impl Into<Element<'a, M>>,
    actions: ApplyActions<M>,
    feedback: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let (label, width) = if actions.restart_required {
        ("Apply and restart", ActionWidth::Dialog)
    } else {
        ("Apply", ActionWidth::Footer)
    };
    let footer = layout::actions([
        controls::Button::new(label, actions.apply)
            .primary()
            .width(width)
            .view(),
        controls::Button::new("Revert", actions.revert)
            .width(ActionWidth::Footer)
            .view(),
    ]);
    with_title(title, page_with_footer(content, footer, feedback))
}

fn with_title<'a, M: 'a>(
    title: impl Into<String>,
    content: Element<'a, M>,
) -> Element<'a, M> {
    let title = container(theme::heading(title)).center_y(LARGE_CONTROL);
    column![title, content]
        .spacing(theme::GAP)
        .height(Fill)
        .into()
}

/// Keep settings actions and save feedback visible beneath scrolling content.
pub fn page_with_footer<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    actions: impl Into<Element<'a, M>>,
    feedback: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let footer = column([actions.into()].into_iter().chain(feedback))
        .spacing(theme::GAP)
        .width(Fill)
        .max_width(PAGE_WIDTH);
    column![page(content), layout::separator(), footer]
        .spacing(theme::GAP)
        .width(Fill)
        .height(Fill)
        .into()
}

/// Give every preference the same trailing control edge and label baseline.
pub fn preference_line<'a, M: 'a>(
    icon: Icon,
    label: impl Into<String>,
    control: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    layout::control_row(
        row![
            container(layout::icon_label(icon, theme::body(label))).width(Fill),
            control.into()
        ]
        .spacing(GAP)
        .align_y(Center),
    )
}

/// Keep labels readable at minimum window width. The trailing control can
/// shrink below its preferred width without moving its right edge.
pub fn flexible_row<'a, M: 'a>(
    icon: Icon,
    label: &str,
    label_width: u32,
    control: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    layout::control_row(
        row![
            container(layout::icon_label(icon, theme::body(label))).width(label_width),
            container(control).width(Fill).align_x(iced::Right),
        ]
        .align_y(Center)
        .spacing(GAP),
    )
}

/// Match the settings gallery's edges and scroll viewport across preference pages.
pub fn preferences<'a, M: 'a>(
    groups: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    let content = container(column(groups).spacing(theme::INSET).width(Fill))
        .padding([0.0, GAP])
        .width(Fill)
        .max_width(864);
    layout::preference_scroll(container(content).center_x(Fill).into())
}

/// The group owns both outer insets. Only add space between the line and its details.
pub fn preference_details<'a, M: 'a>(
    line: Element<'a, M>,
    details: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    column![line]
        .extend(
            details
                .into_iter()
                .map(|detail| container(detail).padding([0.0, GAP]).width(Fill).into()),
        )
        .spacing(GAP)
        .into()
}

/// Group related settings while leaving space for inline notices and confirmations.
pub fn preference_group<'a, M: 'a>(
    items: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    let mut rows = column![];
    for (index, item) in items.into_iter().enumerate() {
        if index > 0 {
            rows = rows.push(container(layout::separator()).padding([0.0, GAP]));
        }
        rows = rows.push(container(item).padding([GAP, 0.0]).width(Fill));
    }
    container(rows)
        .width(Fill)
        .padding([0.0, GAP])
        .style(theme::inset_surface)
        .into()
}

pub fn line<'a, M: 'a>(
    label: impl Into<String>,
    control: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    setting_row(theme::body(label), control)
}

/// Pair a short description with a trailing settings action.
pub fn action_row<'a, M: 'a>(
    label: impl Into<String>,
    detail: impl Into<String>,
    action: Element<'a, M>,
) -> Element<'a, M> {
    let copy = column![theme::body(label), theme::caption(detail).width(Fill)]
        .spacing(2)
        .width(Fill);
    row![copy, action]
        .spacing(theme::INSET)
        .align_y(Center)
        .width(Fill)
        .into()
}

fn setting_row<'a, M: 'a>(
    label: impl Into<Element<'a, M>>,
    control: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    row![container(label).width(LABEL_WIDTH), control.into()]
        .align_y(Center)
        .spacing(theme::GAP)
        .width(Fill)
        .into()
}

pub fn toggle<'a, M: Clone + 'a>(value: bool, message: Option<M>) -> Element<'a, M> {
    let indicator = switch_indicator(value, message.is_some(), 20.0);
    switch_action(button(indicator).padding(0), message)
}

/// Layout of a labeled switch in a settings page.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SwitchLabel<'a> {
    /// Align with the other settings controls.
    #[default]
    Aligned,
    /// Indent the label under its parent setting.
    Dependent,
    /// Give a longer explanation space to wrap beside the switch.
    Described(&'a str),
}

/// A switch always treats the whole row as one pointer and keyboard target.
#[must_use]
pub struct Switch<'a, M> {
    label: String,
    value: bool,
    message: Option<M>,
    layout: SwitchLayout<'a>,
}

enum SwitchLayout<'a> {
    Control,
    Icon(Icon),
    Preference(Icon),
    Label(SwitchLabel<'a>),
}

impl<'a, M: Clone> Switch<'a, M> {
    pub(crate) fn new(label: impl Into<String>, value: bool, message: Option<M>) -> Self {
        Self {
            label: label.into(),
            value,
            message,
            layout: SwitchLayout::Control,
        }
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.layout = SwitchLayout::Icon(icon);
        self
    }
    pub fn preference(mut self, icon: Icon) -> Self {
        self.layout = SwitchLayout::Preference(icon);
        self
    }
    pub fn label(mut self, placement: SwitchLabel<'a>) -> Self {
        self.layout = SwitchLayout::Label(placement);
        self
    }
    pub fn view<'b>(self) -> Element<'b, M>
    where
        M: 'b,
    {
        let Self {
            label,
            value,
            message,
            layout,
        } = self;
        let size = match layout {
            SwitchLayout::Control | SwitchLayout::Icon(_) => INLINE_SWITCH_HEIGHT,
            _ => 20.0,
        };
        let indicator = switch_indicator(value, message.is_some(), size);
        match layout {
            SwitchLayout::Control => {
                let content = layout::control_row(
                    row![theme::body(label).width(Fill), indicator]
                        .spacing(theme::GAP)
                        .align_y(Center),
                );
                switch_action(button(content).width(Fill).padding(0), message)
            }
            SwitchLayout::Icon(icon) => {
                let content = row![
                    icon.tinted(18.0, |_| theme::MUTED_TEXT),
                    theme::body(label).width(Fill),
                    indicator
                ]
                .align_y(Center)
                .spacing(theme::GAP);
                let button = button(container(content).center_y(40))
                    .height(40)
                    .width(Fill)
                    .padding([0.0, theme::GAP]);
                switch_action(button, message)
            }
            SwitchLayout::Preference(icon) => {
                let content = preference_line(icon, label, indicator);
                switch_action(button(content).width(Fill).padding(0), message)
            }
            SwitchLayout::Label(placement) => {
                let content: Element<'b, M> = match placement {
                    SwitchLabel::Aligned => {
                        row![theme::body(label).width(LABEL_WIDTH), indicator]
                            .spacing(GAP)
                            .align_y(Center)
                            .into()
                    }
                    SwitchLabel::Dependent => {
                        row![theme::caption(label).width(LABEL_WIDTH - GAP), indicator,]
                            .spacing(GAP)
                            .align_y(Center)
                            .into()
                    }
                    SwitchLabel::Described(detail) => action_row(label, detail, indicator),
                };
                // Inset dependent labels while keeping their switch in the shared control column.
                let leading = match placement {
                    SwitchLabel::Dependent => GAP,
                    _ => -GAP,
                };
                let button = button(content).padding([UNIT, GAP]);
                container(switch_action(button, message))
                    .padding(Padding::ZERO.left(leading))
                    .into()
            }
        }
    }
}
impl<'a, M: Clone + 'a> From<Switch<'_, M>> for Element<'a, M> {
    fn from(value: Switch<'_, M>) -> Self {
        value.view()
    }
}

const INLINE_SWITCH_HEIGHT: f32 = 18.0;
pub(crate) const INLINE_SWITCH_WIDTH: f32 = 2.0 * INLINE_SWITCH_HEIGHT;

/// A bounded group of short, mutually exclusive settings choices.
pub fn segmented_choice<'a, T: Copy + Eq, M: Clone + 'a>(
    options: impl IntoIterator<Item = (T, &'a str)>,
    selected: T,
    on_select: impl Fn(T) -> M,
) -> Element<'a, M> {
    let choices = crate::ui::menu_segments(options.into_iter().map(|(value, label)| {
        controls::Segment::new(label, value == selected, Some(on_select(value)))
    }));
    container(choices).width(CONTROL_COLUMN_WIDTH).into()
}

/// A visible pair of settings options.
pub fn paired_choice<'a, T: Copy + Eq, M: Clone + 'a>(
    options: [(T, &'a str); 2],
    selected: T,
    on_select: impl Fn(T) -> M,
) -> Element<'a, M> {
    let choices = controls::Segment::options(options, selected, on_select);
    preference_control(crate::ui::menu_segments(choices))
}

// The surrounding button owns input, focus and semantics. This layer only paints.
fn switch_indicator<'a, M: 'a>(value: bool, enabled: bool, size: f32) -> Element<'a, M> {
    let indicator = Indicator {
        target: Some(f32::from(value)),
        paint: move |frame: &mut canvas::Frame,
                     theme: &Theme,
                     bounds: iced::Size,
                     position: f32| {
            let radius = bounds.height / 2.0;
            let track =
                canvas::Path::rounded_rectangle(iced::Point::ORIGIN, bounds, radius.into());
            let palette = theme.palette();
            let opacity = if enabled {
                1.0
            } else {
                0.4
            };
            frame.fill(
                &track,
                Color::WHITE.scale_alpha(0.12 * opacity * (1.0 - position)),
            );
            frame.fill(
                &track,
                palette.primary.scale_alpha(0.85 * opacity * position),
            );
            let center = iced::Point::new(
                radius + (bounds.width - bounds.height) * position,
                radius,
            );
            frame.fill(
                &canvas::Path::circle(center, radius - 2.0),
                palette.text.scale_alpha(opacity),
            );
        },
    };
    canvas(indicator).width(size * 2.0).height(size).into()
}

fn switch_action<'a, M: Clone + 'a>(
    button: button::Button<'a, M>,
    message: Option<M>,
) -> Element<'a, M> {
    controls::action_button(
        button.style(|theme, status| {
            controls::button_style(ButtonStyle::Selection(false), theme, status)
        }),
        message,
    )
}

pub fn groups<'a, M: 'a>(
    sections: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    spaced_groups(sections, SECTION_SPACING)
}

pub(crate) fn spaced_groups<'a, M: 'a>(
    sections: impl IntoIterator<Item = Element<'a, M>>,
    spacing: f32,
) -> Element<'a, M> {
    column(sections)
        .spacing(spacing)
        .padding(Padding::ZERO.bottom(theme::INSET))
        .into()
}

/// A titled group of related settings rows with the standard intra-group spacing.
pub fn section<'a, M: 'a>(
    title: impl Into<String>,
    controls: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    rows(std::iter::once(layout::section_heading(title)).chain(controls))
}

/// Related settings rows under an existing page or step heading.
pub fn rows<'a, M: 'a>(
    controls: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    column(controls).spacing(SECTION_GAP).width(Fill).into()
}

/// Give pickers and custom fields the same column as segmented choices and sliders.
pub fn preference_control<'a, M: 'a>(control: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(control).width(PREFERENCE_WIDTH).into()
}

/// Keeps the slider and its editable value aligned across adjacent settings rows.
pub fn range_value<'a, M: 'a>(
    slider: impl Into<Element<'a, M>>,
    value: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    preference_control(layout::actions([slider.into(), value.into()]))
}

/// Align a read-only value to the same trailing width as the numeric field.
pub fn range_readout<'a, M: 'a>(
    slider: impl Into<Element<'a, M>>,
    value: impl Into<String>,
) -> Element<'a, M> {
    let value = container(theme::caption(value))
        .width(NUMBER_WIDTH)
        .align_x(iced::Right);
    range_value(slider, value)
}

pub fn swatch<'a, M: Clone + 'a>(
    value: theme::Rgb,
    selected: bool,
    message: Option<M>,
) -> Element<'a, M> {
    controls::icon_control(color_chip(value), selected, message)
}

pub(crate) fn color_chip<'a, M: 'a>(value: theme::Rgb) -> Element<'a, M> {
    const SIZE: f32 = crate::icons::GlyphSize::Standard.dips();
    container(Space::new().width(SIZE).height(SIZE))
        .style(move |_| {
            container::Style::default()
                .background(theme::color(value))
                .border(Border::default().rounded(SIZE / 2.0))
        })
        .into()
}

pub fn palette_choice<'a, M: Clone + 'a>(
    label: impl Into<String>,
    palette: theme::Palette,
    selected: bool,
    message: Option<M>,
) -> Element<'a, M> {
    palette_choice_with_action(label, palette, selected, message, None)
}

pub(crate) fn palette_choice_with_action<'a, M: Clone + 'a>(
    label: impl Into<String>,
    palette: theme::Palette,
    selected: bool,
    message: Option<M>,
    trailing: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let caption = typography::compact_label(
        label,
        theme::TextRole::Caption.metrics().0,
        theme::TextRole::Caption.metrics().1,
        iced::alignment::Horizontal::Center,
    );
    let button = button(column![palette_sample(palette), caption].spacing(GAP))
        .padding(PALETTE_CARD_INSET)
        .width(Fill);
    let card = controls::framed_action(
        button,
        message,
        None,
        PANEL_RADIUS,
        move |theme, status| palette_card_style(selected, theme, status),
    );
    // Custom keeps its independent edit target even when selected. The check
    // is decorative and passes clicks through to the card beneath it.
    let marker = trailing.or_else(|| selected.then(|| palette_marker(Icon::Check)));
    if let Some(marker) = marker {
        let inset = PALETTE_CARD_INSET + UNIT;
        let marker = container(marker).width(Fill).align_x(iced::Right).padding(
            Padding::ZERO
                .top(PALETTE_CARD_INSET + PALETTE_SAMPLE_HEIGHT - CONTROL - UNIT)
                .right(inset),
        );
        iced::widget::stack![card, marker].into()
    } else {
        card
    }
}

fn palette_marker<'a, M: 'a>(icon: Icon) -> Element<'a, M> {
    let badge = container(icon.glyph_with(
        crate::icons::GlyphSize::Small,
        crate::icons::GlyphTone::Text,
    ))
    .center(CONTROL - 2.0 * UNIT)
    .style(|_| {
        container::Style::default()
            .background(Color::WHITE.scale_alpha(0.14))
            .border(Border::default().rounded(CONTROL / 2.0))
    });
    container(badge).center(CONTROL).into()
}

pub(crate) fn palette_edit<'a, M: Clone + 'a>(message: M) -> Element<'a, M> {
    controls::framed_action(
        button(palette_marker(Icon::Edit)).padding(0),
        Some(message),
        None,
        CONTROL / 2.0,
        |theme, status| controls::selection_style(false, theme, status),
    )
}

fn palette_card_style(
    selected: bool,
    theme: &Theme,
    status: button::Status,
) -> button::Style {
    let mut style = controls::selection_style(false, theme, status);
    // Keep the gallery edges visible even when the pointer is elsewhere.
    if style.background.is_none() {
        style.background = Some(Color::WHITE.scale_alpha(0.055).into());
    }
    if selected {
        style.border = style
            .border
            .width(1.0)
            .color(theme.palette().text.scale_alpha(0.30));
    } else if status == button::Status::Hovered {
        style.border = sample_border().rounded(style.border.radius);
    }
    style
}

struct PaletteSample(theme::Palette);

impl<M> canvas::Program<M> for PaletteSample {
    type State = ();

    fn draw(
        &self,
        (): &(),
        renderer: &iced::Renderer,
        theme: &Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let accent = theme::color(self.0.accent);
        let ink = theme::color(self.0.foreground);
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let mut bar = |x: f32, y: f32, width: f32, height: f32, color| {
            let path = canvas::Path::rounded_rectangle(
                iced::Point::new(x, y),
                iced::Size::new(width.max(0.0), height),
                (height / 2.0).min(SMALL_RADIUS).into(),
            );
            frame.fill(&path, color);
        };
        let panel = bounds.width - 24.0;
        bar(
            0.0,
            0.0,
            bounds.width,
            bounds.height,
            crate::desktop::frame_paint(accent, theme.palette().background.a),
        );
        bar(
            18.0,
            6.0,
            panel,
            bounds.height - 12.0,
            theme::workspace_color(self.0.background),
        );
        for y in [14.0, 26.0, 38.0, 50.0, bounds.height - 18.0] {
            let alpha = if y < 20.0 {
                1.0
            } else {
                0.60
            };
            bar(
                7.0,
                y,
                5.0,
                5.0,
                crate::desktop::frame_ink(self.0.accent).scale_alpha(alpha),
            );
        }
        let line = panel - 16.0;
        bar(26.0, 15.0, line * 0.56, 5.0, ink);
        bar(26.0, 29.0, line, 3.0, ink.scale_alpha(0.36));
        bar(26.0, 37.0, line * 0.76, 3.0, ink.scale_alpha(0.36));
        bar(26.0, 45.0, line * 0.84, 3.0, ink.scale_alpha(0.36));
        bar(26.0, bounds.height - 26.0, line * 0.44, 10.0, ink);
        vec![frame.into_geometry()]
    }
}

fn palette_sample<'a, M: 'a>(palette: theme::Palette) -> Element<'a, M> {
    container(canvas(PaletteSample(palette)).width(Fill).height(Fill))
        .width(Fill)
        .height(PALETTE_SAMPLE_HEIGHT)
        .style(move |_| {
            container::Style::default()
                .background(theme::color(palette.background))
                .border(sample_border().rounded(SMALL_RADIUS))
        })
        .into()
}

fn sample_border() -> Border {
    Border::default()
        .color(Color::WHITE.scale_alpha(0.12))
        .width(1.0)
}
