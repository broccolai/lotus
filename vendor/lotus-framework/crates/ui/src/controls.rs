//! Buttons, links and choices using shared control styles.

mod selection;

use iced::advanced::text::{Shaping, Wrapping};
use iced::widget::{button, container, responsive, row, tooltip};
use iced::{Border, Color, Element, Fill, Length, Padding, Theme};
use lotus_framework_core::theme::metrics::{
    COMPACT_CONTROL, CONTROL, CONTROL_RADIUS, DIALOG_ACTION_WIDTH, FOOTER_ACTION_WIDTH,
    GAP, LARGE_CONTROL, ROW_ACTION_WIDTH, UNIT,
};
use lotus_framework_core::theme::{
    ACCENT_CONTROL_HOVER_OPACITY, ACCENT_CONTROL_OPACITY, ACCENT_CONTROL_PRESS_OPACITY,
    CONTROL_HOVER_OPACITY, CONTROL_PRESS_OPACITY, ROW_SELECTION_OPACITY,
};
use selection::Track;

use crate::icons::{GlyphSize, GlyphTone, Icon};
use crate::theme::TextRole;
use crate::{focus, layout, surfaces, theme, typography};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ActionRole {
    #[default]
    Standard,
    Primary,
    Destructive,
    Toggle(bool),
    Artwork,
}

/// Width of the complete action, including its padding and hit area.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ActionWidth {
    /// Fit the label and optional icon within the available space.
    #[default]
    Fit,
    /// Fill the width offered by the parent layout.
    Fill,
    /// Align a list's primary actions across rows with different labels.
    Row,
    /// Matching actions in a settings footer.
    Footer,
    /// Matching actions in a confirmation dialog.
    Dialog,
}

/// Density of the action. The text and icon keep their standard sizes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ActionHeight {
    Compact,
    #[default]
    Regular,
    Large,
}

impl ActionHeight {
    const fn dips(self) -> f32 {
        match self {
            Self::Compact => COMPACT_CONTROL,
            Self::Regular => CONTROL,
            Self::Large => LARGE_CONTROL,
        }
    }
}

/// Width of a control that opens an anchored picker.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PickerWidth {
    /// Fit the label up to the maximum width for a toolbar picker.
    #[default]
    Fit,
    /// Align with dropdowns in a settings row.
    Setting,
    Fill,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[must_use]
struct ActionStyle {
    role: ActionRole,
    width: ActionWidth,
    height: ActionHeight,
}

const ACTION_ICON_SIZE: f32 = GlyphSize::Standard.dips();

#[derive(Clone, Copy)]
pub(crate) enum ButtonStyle {
    Action(ActionRole),
    Selection(bool),
    RowSelection(bool),
    AccentSelection(bool),
    Link,
}

pub(crate) fn activate<'a, M: Clone + 'a>(
    widget: impl Into<Element<'a, M>>,
    message: Option<M>,
) -> Element<'a, M> {
    let widget = widget.into();
    match message {
        Some(message) => focus::action(widget, message),
        None => widget,
    }
}

pub(crate) fn action_button<'a, M: Clone + 'a>(
    button: button::Button<'a, M>,
    message: Option<M>,
) -> Element<'a, M> {
    activate(button.on_press_maybe(message.clone()), message)
}

/// Apply one silhouette to every button state and its separate focus outline.
pub(crate) fn framed_action<'a, M: Clone + 'a>(
    button: button::Button<'a, M>,
    message: Option<M>,
    id: Option<iced::widget::Id>,
    radius: f32,
    paint: impl Fn(&Theme, button::Status) -> button::Style + 'a,
) -> Element<'a, M> {
    let button = button
        .on_press_maybe(message.clone())
        .style(move |theme, status| {
            let mut style = paint(theme, status);
            style.border.radius = radius.into();
            style
        });
    match message {
        Some(message) => focus::action_with_outline(button.into(), message, id, radius),
        None => button.into(),
    }
}

/// Keep the button responsible for presses and focus. The moving wash
/// replaces only the transient hover fill on unselected rows.
pub(crate) fn row_action<'a, M: Clone + 'a>(
    button: button::Button<'a, M>,
    message: Option<M>,
    id: Option<iced::widget::Id>,
    radius: f32,
    role: ButtonStyle,
) -> Element<'a, M> {
    let enabled = message.is_some()
        && matches!(
            role,
            ButtonStyle::RowSelection(false) | ButtonStyle::Selection(false)
        );
    let target = framed_action(button, message, id, radius, move |theme, status| {
        let status = if enabled && status == button::Status::Hovered {
            button::Status::Active
        } else {
            status
        };
        button_style(role, theme, status)
    });
    crate::motion::row_hover(target, enabled, radius, CONTROL_HOVER_OPACITY)
}

pub(crate) fn selection_style(
    selected: bool,
    theme: &Theme,
    status: button::Status,
) -> button::Style {
    button_style(ButtonStyle::RowSelection(selected), theme, status)
}

/// A single action, optionally placed in a group that supplies its own width.
/// Declare alternate labels on every frame so the hit target stays stationary.
#[must_use]
pub struct Button<M> {
    label: String,
    role: ActionRole,
    width: Option<ActionWidth>,
    height: Option<ActionHeight>,
    icon: Option<Icon>,
    message: Option<M>,
    progress: Option<(String, bool)>,
    completion: Option<(String, bool)>,
}

impl<M: Clone> Button<M> {
    pub fn new(label: impl Into<String>, message: impl Into<Option<M>>) -> Self {
        Self {
            label: label.into(),
            role: ActionRole::Standard,
            width: None,
            height: None,
            icon: None,
            message: message.into(),
            progress: None,
            completion: None,
        }
    }

    /// Explicit dimensions override role defaults in any order. A parent command
    /// group may still assign a shared width to all of its children.
    pub fn width(mut self, width: ActionWidth) -> Self {
        self.width = Some(width);
        self
    }

    pub fn height(mut self, height: ActionHeight) -> Self {
        self.height = Some(height);
        self
    }

    pub fn primary(mut self) -> Self {
        self.role = ActionRole::Primary;
        self
    }

    pub fn destructive(mut self) -> Self {
        self.role = ActionRole::Destructive;
        self
    }

    pub fn toggle(mut self, selected: bool) -> Self {
        self.role = ActionRole::Toggle(selected);
        self
    }

    pub fn on_artwork(mut self) -> Self {
        self.role = ActionRole::Artwork;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// While running, suppress activation and take precedence over completion.
    pub fn busy(mut self, label: impl Into<String>, running: bool) -> Self {
        self.progress = Some((label.into(), running));
        self
    }

    pub fn completed(mut self, label: impl Into<String>, complete: bool) -> Self {
        self.completion = Some((label.into(), complete));
        self
    }

    pub fn view<'a>(self) -> Element<'a, M>
    where
        M: 'a,
    {
        // Resolve role defaults once so explicitly chosen dimensions always win.
        let width = self.width.unwrap_or(match self.role {
            ActionRole::Toggle(_) => ActionWidth::Fill,
            _ => ActionWidth::Fit,
        });
        let height = self.height.unwrap_or(match self.role {
            ActionRole::Artwork => ActionHeight::Compact,
            _ => ActionHeight::Regular,
        });
        let style = ActionStyle {
            role: self.role,
            width,
            height,
        };
        let busy = matches!(self.progress, Some((_, true)));
        let mut label = self.label;
        let mut reserved: f32 = 0.0;
        // Only measure labels that are not currently displayed. The renderer
        // measures the visible one for both sizing and truncation.
        for (mut alternate, active) in
            [self.completion, self.progress].into_iter().flatten()
        {
            if active {
                std::mem::swap(&mut label, &mut alternate);
            }
            if width == ActionWidth::Fit {
                reserved = reserved.max(action_width(&alternate, self.icon));
            }
        }
        text_action(
            label,
            self.icon,
            style,
            self.message.filter(|_| !busy),
            reserved,
            busy,
        )
    }
}

impl<'a, M: Clone + 'a> From<Button<M>> for Element<'a, M> {
    fn from(button: Button<M>) -> Self {
        button.view()
    }
}

fn icon_width(label: &str, icon: Option<Icon>) -> f32 {
    match icon {
        None => 0.0,
        Some(_) if label.is_empty() => ACTION_ICON_SIZE,
        Some(_) => ACTION_ICON_SIZE + GAP,
    }
}

fn action_width(label: &str, icon: Option<Icon>) -> f32 {
    typography::measure(
        label,
        TextRole::Body.metrics().0,
        theme::font(TextRole::Body),
    ) + icon_width(label, icon)
}

fn text_action<'a, M: Clone + 'a>(
    label: String,
    icon: Option<Icon>,
    style: ActionStyle,
    message: Option<M>,
    reserved: f32,
    busy: bool,
) -> Element<'a, M> {
    let visual = ButtonStyle::Action(style.role);
    let disabled = message.is_none() && !busy;
    let text_size = TextRole::Body.metrics().0;
    let font = theme::font(TextRole::Body);
    let label_width = typography::measure(&label, text_size, font);
    let icon_slot = icon_width(&label, icon);
    let width = match style.width {
        ActionWidth::Fit => {
            Length::Fixed((label_width + icon_slot).max(reserved).ceil() + 2.0 * GAP)
        }
        ActionWidth::Fill => Fill,
        ActionWidth::Row => Length::Fixed(ROW_ACTION_WIDTH),
        ActionWidth::Footer => Length::Fixed(FOOTER_ACTION_WIDTH),
        ActionWidth::Dialog => Length::Fixed(DIALOG_ACTION_WIDTH),
    };
    let height = style.height.dips();
    let content = responsive(move |space| {
        let available = (space.width - icon_slot).max(0.0);
        let visible = if label_width <= available {
            label.clone()
        } else {
            typography::fit(&label, text_size, font, available)
        };
        let truncated = visible != label;
        let text = theme::body(visible)
            .wrapping(Wrapping::None)
            .shaping(Shaping::Advanced);
        let content: Element<'_, M> = match icon {
            Some(icon) => {
                let ink = if disabled {
                    icon.disabled(ACTION_ICON_SIZE)
                } else {
                    icon.tinted(ACTION_ICON_SIZE, move |theme| {
                        button_style(visual, theme, button::Status::Active).text_color
                    })
                };
                if label.is_empty() {
                    ink.into()
                } else {
                    row![ink, text].align_y(iced::Center).spacing(GAP).into()
                }
            }
            None => text.into(),
        };
        let centered = container(content).center(Fill).clip(true);
        if truncated {
            surfaces::help(centered, label.as_str(), tooltip::Position::Bottom)
        } else {
            centered.into()
        }
    });
    let button = button(content)
        .width(width)
        .height(height)
        .padding([0.0, GAP])
        .clip(true)
        .style(move |theme, status| {
            let status = if busy && status == button::Status::Disabled {
                button::Status::Active
            } else {
                status
            };
            button_style(visual, theme, status)
        });
    action_button(button, message)
}

/// One square target for toolbar actions, with optional selection and hover help.
#[must_use]
pub struct IconButton<M> {
    icon: Icon,
    message: Option<M>,
    hint: Option<String>,
    hint_position: tooltip::Position,
    selected_icon: Option<Icon>,
    selected: bool,
}

impl<M: Clone> IconButton<M> {
    pub fn new(icon: Icon, message: impl Into<Option<M>>) -> Self {
        Self {
            icon,
            message: message.into(),
            hint: None,
            hint_position: tooltip::Position::Bottom,
            selected_icon: None,
            selected: false,
        }
    }
    pub fn hint(mut self, label: impl Into<String>) -> Self {
        self.hint = Some(label.into());
        self
    }
    pub fn hint_position(mut self, position: tooltip::Position) -> Self {
        self.hint_position = position;
        self
    }

    /// Show an alternate glyph inside the same target when selected.
    pub fn selected_icon(mut self, icon: Icon) -> Self {
        self.selected_icon = Some(icon);
        self
    }

    pub fn selected(mut self, value: bool) -> Self {
        self.selected = value;
        self
    }
    pub fn view<'a>(self) -> Element<'a, M>
    where
        M: 'a,
    {
        let icon = if self.selected {
            self.selected_icon.unwrap_or(self.icon)
        } else {
            self.icon
        };
        let enabled = self.message.is_some();
        let action = if self.selected_icon.is_some() {
            crate::motion::reveal(
                if self.selected {
                    "selected"
                } else {
                    ""
                },
                action_button(icon_target(self.icon, false, enabled), self.message.clone()),
                action_button(icon_target(icon, self.selected, enabled), self.message),
            )
        } else {
            action_button(icon_target(icon, self.selected, enabled), self.message)
        };
        match self.hint {
            Some(hint) => surfaces::action_hint(action, hint, self.hint_position),
            None => action,
        }
    }
}

impl<'a, M: Clone + 'a> From<IconButton<M>> for Element<'a, M> {
    fn from(value: IconButton<M>) -> Self {
        value.view()
    }
}

pub(crate) fn icon_target<'a, M: 'a>(
    icon: Icon,
    selected: bool,
    enabled: bool,
) -> button::Button<'a, M> {
    let tone = if selected {
        GlyphTone::Accent
    } else {
        GlyphTone::Muted
    };
    icon_frame(icon.styled(GlyphSize::Standard, tone, enabled), selected)
}

pub(crate) fn icon_control<'a, M: Clone + 'a>(
    icon: impl Into<Element<'a, M>>,
    selected: bool,
    message: Option<M>,
) -> Element<'a, M> {
    action_button(icon_frame(icon, selected), message)
}

fn icon_frame<'a, M: 'a>(
    icon: impl Into<Element<'a, M>>,
    selected: bool,
) -> button::Button<'a, M> {
    button(container(icon).center(CONTROL))
        .padding(0)
        .style(move |theme, status| {
            button_style(ButtonStyle::Selection(selected), theme, status)
        })
}

pub fn link<'a, M: Clone + 'a>(
    label: impl Into<String>,
    message: Option<M>,
) -> Element<'a, M> {
    container(link_button(label, message))
        .padding(Padding::ZERO.left(-GAP))
        .into()
}

/// Preserve equal hit padding when the link is centered.
pub(crate) fn link_button<'a, M: Clone + 'a>(
    label: impl Into<String>,
    message: Option<M>,
) -> Element<'a, M> {
    let label = theme::body(label).wrapping(Wrapping::None);
    let button = button(container(label).center_y(Fill).clip(true))
        .height(COMPACT_CONTROL)
        .padding([0.0, GAP])
        .style(|theme, status| button_style(ButtonStyle::Link, theme, status));
    action_button(button, message)
}

pub fn disclosure<'a, M: Clone + 'a>(
    label: impl Into<String>,
    expanded: bool,
    message: Option<M>,
) -> Element<'a, M> {
    action_button(disclosure_button(label, expanded), message)
}

pub(crate) fn disclosure_button<'a, M: 'a>(
    label: impl Into<String>,
    expanded: bool,
) -> button::Button<'a, M> {
    picker_button(label, expanded, PickerWidth::Fit)
}

pub(crate) fn picker_button<'a, M: 'a>(
    label: impl Into<String>,
    expanded: bool,
    width: PickerWidth,
) -> button::Button<'a, M> {
    const CHEVRON: f32 = GlyphSize::Standard.dips();
    const CHEVRON_GAP: f32 = 6.0;
    let label = label.into();
    let size = TextRole::Body.metrics().0;
    let font = theme::font(TextRole::Body);
    let full_width = typography::measure(&label, size, font);
    let width = match width {
        PickerWidth::Fit => Length::Fixed(
            (full_width.ceil() + CHEVRON + CHEVRON_GAP + 2.0 * GAP)
                .min(2.0 * crate::fields::CHOICE_WIDTH),
        ),
        PickerWidth::Setting => Length::Fixed(crate::fields::CHOICE_WIDTH),
        PickerWidth::Fill => Fill,
    };
    let content = responsive(move |space| {
        let available = (space.width - CHEVRON - CHEVRON_GAP).max(0.0);
        let visible = if full_width <= available {
            label.clone()
        } else {
            typography::fit(&label, size, font, available)
        };
        let truncated = visible != label;
        let text = theme::body(visible)
            .wrapping(Wrapping::None)
            .shaping(Shaping::Advanced);
        let content = row![
            container(text).width(Fill).clip(true),
            Icon::ChevronDown.tinted(CHEVRON, |_| theme::MUTED_TEXT),
        ]
        .spacing(CHEVRON_GAP)
        .align_y(iced::Center);
        let content = container(content).center_y(Fill).clip(true);
        if truncated {
            surfaces::help(content, label.as_str(), tooltip::Position::Bottom)
        } else {
            content.into()
        }
    });
    button(content)
        .width(width)
        .height(CONTROL)
        .padding([0.0, GAP])
        .clip(true)
        .style(move |theme, status| {
            let mut style = button_style(ButtonStyle::Selection(expanded), theme, status);
            if status == button::Status::Active {
                style.background = Some(Color::WHITE.scale_alpha(0.04).into());
            }
            style
        })
}

pub(crate) fn disclosure_content<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    selected: bool,
) -> button::Button<'a, M> {
    let indicator = Icon::ChevronDown.tinted(16.0, |_| theme::MUTED_TEXT);
    let content = row![content.into(), indicator]
        .spacing(6)
        .align_y(iced::Center);
    button(container(content).center_y(CONTROL))
        .height(CONTROL)
        .padding([0.0, GAP])
        .style(move |theme, status| {
            button_style(ButtonStyle::Selection(selected), theme, status)
        })
}

/// One choice in a segmented control. Omit the action for a disabled choice.
pub struct Segment<M> {
    pub label: String,
    pub selected: bool,
    pub action: Option<M>,
}

impl<M> Segment<M> {
    /// Build a single-selection group from the same values that drive navigation.
    pub fn options<T: Copy + Eq, L: Into<String>, I>(
        options: I,
        selected: T,
        on_select: impl Fn(T) -> M,
    ) -> impl ExactSizeIterator<Item = Self>
    where
        I: IntoIterator<Item = (T, L)>,
        I::IntoIter: ExactSizeIterator,
    {
        options.into_iter().map(move |(value, label)| {
            Self::new(label, value == selected, Some(on_select(value)))
        })
    }

    pub fn new(
        label: impl Into<String>,
        selected: bool,
        action: impl Into<Option<M>>,
    ) -> Self {
        Self {
            label: label.into(),
            selected,
            action: action.into(),
        }
    }
}

/// A single tab stop. Both heights share one animated track.
pub(crate) fn segments<'a, M: Clone + 'a>(
    choices: impl IntoIterator<Item = Segment<M>>,
    height: ActionHeight,
) -> Element<'a, M> {
    text_segments(choices, height, Track::Choices)
}

pub(crate) fn page_tabs<'a, M: Clone + 'a>(
    choices: impl IntoIterator<Item = Segment<M>>,
) -> Element<'a, M> {
    text_segments(choices, ActionHeight::Regular, Track::Pages)
}

fn text_segments<'a, M: Clone + 'a>(
    choices: impl IntoIterator<Item = Segment<M>>,
    height: ActionHeight,
    track: Track,
) -> Element<'a, M> {
    let items = choices.into_iter().map(|choice| (choice, None));
    segment_group(items, height, track)
}

/// Compact illustrated choices. The segment label becomes a delayed hover hint.
pub fn graphic_segments<'a, M: Clone + 'a>(
    choices: impl IntoIterator<Item = (Segment<M>, Element<'a, M>)>,
) -> Element<'a, M> {
    let items = choices
        .into_iter()
        .map(|(choice, icon)| (choice, Some(icon)));
    segment_group(items, ActionHeight::Compact, Track::Choices)
}

fn segment_group<'a, M: Clone + 'a>(
    choices: impl IntoIterator<Item = (Segment<M>, Option<Element<'a, M>>)>,
    height: ActionHeight,
    track: Track,
) -> Element<'a, M> {
    let mut count = 0;
    let mut actions = Vec::new();
    let mut selected = None;
    let buttons = layout::choices(choices.into_iter().enumerate().map(
        |(index, (choice, content))| {
            count += 1;
            if let Some(action) = &choice.action {
                if choice.selected {
                    selected = Some(actions.len());
                }
                actions.push((index, action.clone()));
            }
            let make = |label| {
                segment_button(label, choice.selected, height, track)
                    .on_press_maybe(choice.action)
            };
            if let Some(graphic) = content {
                surfaces::action_hint(
                    make(graphic),
                    choice.label,
                    tooltip::Position::Bottom,
                )
            } else {
                make(typography::compact_label(
                    choice.label,
                    TextRole::Body.metrics().0,
                    height.dips(),
                    iced::alignment::Horizontal::Center,
                ))
                .into()
            }
        },
    ));
    let (Some(first), Some(last)) = (actions.first(), actions.last()) else {
        return buttons;
    };
    let next = selected.map_or(first, |index| &actions[(index + 1) % actions.len()]);
    let previous = selected.map_or(last, |index| {
        &actions[index.checked_sub(1).unwrap_or(actions.len() - 1)]
    });
    let (focused_index, current) = &actions[selected.unwrap_or_default()];
    let buttons = focus::segments(
        buttons,
        focus::Segments {
            focused_index: *focused_index,
            selected: current.clone(),
            previous: previous.1.clone(),
            next: next.1.clone(),
            first: first.1.clone(),
            last: last.1.clone(),
        },
    );
    if selected.is_some() {
        selection::behind(buttons, *focused_index, count, height.dips(), track)
    } else {
        buttons
    }
}

fn segment_button<'a, M: Clone + 'a>(
    label: Element<'a, M>,
    selected: bool,
    height: ActionHeight,
    track: Track,
) -> button::Button<'a, M> {
    let height = height.dips();
    button(label)
        .width(Fill)
        .height(height)
        .padding([0.0, UNIT])
        .clip(true)
        .style(move |theme: &Theme, status| {
            let mut style = button_style(ButtonStyle::Selection(false), theme, status);
            if selected && status != button::Status::Disabled {
                style.text_color = if track == Track::Pages {
                    theme.palette().primary
                } else {
                    theme.palette().text
                };
            } else if status != button::Status::Disabled {
                style.text_color = theme::MUTED_TEXT;
            }
            style
        })
}

pub(crate) fn button_style(
    role: ButtonStyle,
    theme: &Theme,
    status: button::Status,
) -> button::Style {
    let palette = theme.palette();
    let active = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let opacity = match status {
        button::Status::Hovered => CONTROL_HOVER_OPACITY,
        button::Status::Pressed => CONTROL_PRESS_OPACITY,
        _ => 0.0,
    };
    let accent_opacity = match status {
        button::Status::Hovered => ACCENT_CONTROL_HOVER_OPACITY,
        button::Status::Pressed => ACCENT_CONTROL_PRESS_OPACITY,
        _ => ACCENT_CONTROL_OPACITY,
    };
    let (fill, ink) = match role {
        ButtonStyle::Action(ActionRole::Standard | ActionRole::Toggle(false))
        | ButtonStyle::Selection(false)
        | ButtonStyle::RowSelection(false)
        | ButtonStyle::AccentSelection(false) => {
            (Color::WHITE.scale_alpha(opacity), palette.text)
        }
        ButtonStyle::Selection(true) => (
            Color::WHITE.scale_alpha(opacity.max(CONTROL_PRESS_OPACITY)),
            palette.primary,
        ),
        ButtonStyle::Action(ActionRole::Primary) => (
            palette.primary.scale_alpha(if active {
                0.9
            } else {
                1.0
            }),
            theme.extended_palette().primary.base.text,
        ),
        ButtonStyle::RowSelection(true) | ButtonStyle::Action(ActionRole::Toggle(true)) => {
            (
                Color::WHITE.scale_alpha(opacity.max(ROW_SELECTION_OPACITY)),
                palette.text,
            )
        }
        ButtonStyle::AccentSelection(true) => {
            (palette.primary.scale_alpha(accent_opacity), palette.text)
        }
        ButtonStyle::Action(ActionRole::Destructive) => {
            (palette.danger.scale_alpha(accent_opacity), palette.danger)
        }
        ButtonStyle::Link => (
            Color::WHITE.scale_alpha(opacity * 0.65),
            if active {
                palette.primary
            } else {
                palette.text
            },
        ),
        ButtonStyle::Action(ActionRole::Artwork) => (
            theme::chrome(theme).scale_alpha(if active {
                1.0
            } else {
                0.86
            }),
            if status == button::Status::Hovered {
                palette.primary
            } else {
                palette.text
            },
        ),
    };
    // Fading both the accent and its inverse label leaves dark ink on a dark surface.
    let (fill, ink) = if status == button::Status::Disabled {
        let fill = if matches!(role, ButtonStyle::Action(ActionRole::Primary)) {
            palette.text.scale_alpha(0.10)
        } else {
            fill.scale_alpha(0.5)
        };
        (fill, palette.text.scale_alpha(theme::DISABLED_INK))
    } else {
        (fill, ink)
    };
    button::Style {
        background: (fill.a > 0.0).then(|| fill.into()),
        text_color: ink,
        border: if matches!(role, ButtonStyle::Action(ActionRole::Artwork)) {
            Border {
                color: Color::WHITE.scale_alpha(if active {
                    0.18
                } else {
                    0.11
                }),
                width: 1.0,
                radius: CONTROL_RADIUS.into(),
            }
        } else {
            Border::default().rounded(CONTROL_RADIUS)
        },
        ..button::Style::default()
    }
}
