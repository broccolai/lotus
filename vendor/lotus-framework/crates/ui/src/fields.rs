//! Text entry, dropdowns and ranges with consistent settings geometry.

mod choice;
mod inline;

use std::ops::RangeInclusive;

use iced::widget::{Id, Space, container, slider, stack, text_input};
use iced::{Border, Center, Color, Element, Fill, Length, Padding, Pixels, Theme};
use lotus_framework_core::theme::metrics::{
    COMPACT_CONTROL, CONTROL, CONTROL_RADIUS, GAP, UNIT,
};

pub use self::choice::choice;
pub use self::inline::InlineEditor;
use crate::focus;
use crate::icons::Icon;
use crate::theme::{self, TextRole};

pub(crate) const CHOICE_WIDTH: f32 = 132.0;
pub(crate) const NUMBER_WIDTH: f32 = 52.0;
pub(crate) const RANGE_HEIGHT: f32 = 20.0;
pub(crate) const QUANTITY_WIDTH: f32 = 144.0;
const RAIL_HEIGHT: f32 = 3.0;
// Text inputs reserve a fixed line box. Derive the insets from the same
// heights used by adjacent buttons, even in compact percentage editors.
const INPUT_LINE: f32 = 16.0;
const PERCENT_SUFFIX_WIDTH: f32 = 16.0;
const INPUT_INSET: f32 = (CONTROL - INPUT_LINE) / 2.0;
const NUMBER_INSET: f32 = (COMPACT_CONTROL - INPUT_LINE) / 2.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryKind {
    Text,
    Search,
    Number,
    /// Body-sized numeric cell that aligns with adjacent row controls.
    TableNumber,
    /// A numeric percentage with a fixed, non-editable suffix.
    Percentage,
    /// A short time or duration field such as h:mm.
    Time,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EntryWidth {
    /// Use the width of the selected field kind.
    #[default]
    Default,
    /// Align with the standard dropdown width in a settings row.
    Compact,
    /// Fill the width offered by the parent layout.
    Fill,
}

/// Single-line input. Omitting the edit handler disables the field.
#[must_use]
pub struct Input<'a, M> {
    widget: text_input::TextInput<'a, M>,
    kind: EntryKind,
    width: EntryWidth,
}

impl<'a, M: Clone + 'a> Input<'a, M> {
    pub fn new(kind: EntryKind, placeholder: &str, value: &str) -> Self {
        Self {
            widget: text_input(placeholder, value),
            kind,
            width: EntryWidth::Default,
        }
    }

    pub fn id(mut self, id: Id) -> Self {
        self.widget = self.widget.id(id);
        self
    }

    pub fn on_edit(mut self, edit: impl Fn(String) -> M + 'a) -> Self {
        self.widget = self.widget.on_input(edit);
        self
    }

    pub fn on_submit(mut self, message: M) -> Self {
        self.widget = self.widget.on_submit(message);
        self
    }

    pub fn width(mut self, width: EntryWidth) -> Self {
        self.width = width;
        self
    }

    pub fn view(self) -> Element<'a, M> {
        let width = match (self.kind, self.width) {
            (EntryKind::Time, EntryWidth::Default) => Length::Fixed(100.0),
            (_, EntryWidth::Compact) => Length::Fixed(CHOICE_WIDTH),
            (EntryKind::Number | EntryKind::Percentage, EntryWidth::Default) => {
                Length::Fixed(NUMBER_WIDTH)
            }
            _ => Fill,
        };
        let (size, _) = TextRole::Body.metrics();
        let input = self
            .widget
            .font(theme::BODY_FONT)
            .size(size)
            .line_height(Pixels(INPUT_LINE))
            .width(width)
            .padding([INPUT_INSET, GAP])
            .style(input_style);
        match self.kind {
            EntryKind::Text => input.into(),
            EntryKind::Time => input.font(theme::FIGURES).into(),
            EntryKind::TableNumber => input
                .font(theme::FIGURES)
                .align_x(iced::Right)
                .style(|theme, status| {
                    let mut style = number_style(theme, status);
                    if status == text_input::Status::Active {
                        style.background = theme.palette().text.scale_alpha(0.04).into();
                        style.border.color = Color::TRANSPARENT;
                    }
                    style
                })
                .into(),
            EntryKind::Number => input
                .font(theme::font(TextRole::Number))
                .align_x(Center)
                .padding([NUMBER_INSET, UNIT])
                .style(number_style)
                .into(),
            EntryKind::Percentage => {
                let input = input
                    .font(theme::font(TextRole::Number))
                    .align_x(Center)
                    .padding(
                        Padding::from([NUMBER_INSET, UNIT]).right(PERCENT_SUFFIX_WIDTH),
                    )
                    .style(number_style);
                let unit = container(theme::caption("%"))
                    .height(COMPACT_CONTROL)
                    .width(Fill)
                    .align_x(iced::Right)
                    .align_y(Center)
                    .padding(Padding::ZERO.right(UNIT));
                stack![input, unit].width(width).into()
            }
            EntryKind::Search => {
                let input = input
                    .padding(Padding::from([INPUT_INSET, GAP]).left(CONTROL))
                    .style(search_style);
                let icon = container(
                    Icon::Search.tinted(crate::icons::GlyphSize::Standard.dips(), |_| {
                        theme::MUTED_TEXT
                    }),
                )
                .height(CONTROL)
                .align_y(Center)
                .padding(Padding::ZERO.left(GAP));
                stack![input, icon].width(width).into()
            }
        }
    }
}

impl<'a, M: Clone + 'a> From<Input<'a, M>> for Element<'a, M> {
    fn from(value: Input<'a, M>) -> Self {
        value.view()
    }
}

/// The standard editable search field with a stable focus target.
pub(crate) fn search<'a, M: Clone + 'a>(
    placeholder: &str,
    value: &str,
    id: Id,
    on_edit: impl Fn(String) -> M + 'a,
) -> Element<'a, M> {
    Input::new(EntryKind::Search, placeholder, value)
        .id(id)
        .on_edit(on_edit)
        .view()
}

pub fn table_number_heading<'a, M: 'a>(label: impl Into<String>) -> Element<'a, M> {
    container(crate::layout::column_heading(label))
        .padding(Padding::ZERO.right(GAP))
        .into()
}

/// A compact value that becomes an editor only while active. The caller owns
/// the raw digits and may use grouping separators in the resting readout.
pub fn amount<'a, M: Clone + 'a>(icon: Icon, display: &str, edit: M) -> Element<'a, M> {
    use crate::icons::{GlyphSize, GlyphTone};
    let content = crate::layout::actions([
        icon.glyph_with(GlyphSize::Standard, GlyphTone::Muted),
        crate::typography::tabular_number(display),
        Icon::Edit.glyph_with(GlyphSize::Small, GlyphTone::Muted),
    ]);
    let button = iced::widget::button(container(content).height(CONTROL).align_y(Center))
        .padding([0.0, GAP])
        .style(|theme, status| {
            let mut style = crate::controls::selection_style(false, theme, status);
            if status == iced::widget::button::Status::Active {
                style.background = Some(theme.palette().text.scale_alpha(0.065).into());
            }
            style
        });
    crate::controls::action_button(button, Some(edit))
}

/// Align the editable value with the other values in a property column while
/// keeping the full button inset available for pointer and keyboard feedback.
pub fn amount_readout<'a, M: Clone + 'a>(label: String, edit: M) -> Element<'a, M> {
    use crate::controls::{ActionRole, ButtonStyle, action_button, button_style};

    let button = iced::widget::button(
        container(theme::quantity(label))
            .height(CONTROL)
            .align_y(Center),
    )
    .padding([0.0, GAP])
    .style(|theme, status| {
        button_style(ButtonStyle::Action(ActionRole::Standard), theme, status)
    });
    let button = action_button(button, Some(edit));
    container(button).padding(Padding::ZERO.right(-GAP)).into()
}

// Accept grouped whole numbers pasted from a readout. Keep invalid text intact
// so the owner can reject it instead of silently changing its meaning.
fn ungroup(mut value: String) -> String {
    value.retain(|ch| !matches!(ch, ',' | ' ' | '\u{a0}' | '\u{202f}'));
    value
}

/// A live whole-number field in a form. The owner validates range and empty drafts.
pub fn labeled_amount<'a, M: Clone + 'a>(
    label: impl Into<String>,
    value: &str,
    id: Id,
    edit: impl Fn(String) -> M + 'a,
) -> Element<'a, M> {
    let input = Input::new(EntryKind::Number, "Amount", value)
        .width(EntryWidth::Fill)
        .id(id)
        .on_edit(move |value| edit(ungroup(value)))
        .view();
    iced::widget::column![theme::caption(label), input]
        .spacing(lotus_framework_core::theme::metrics::UNIT)
        .width(Fill)
        .into()
}

/// A right-aligned whole-number edit in a table, with a quote or default as the hint.
pub fn table_amount<'a, M: Clone + 'a>(
    placeholder: &str,
    value: &str,
    edit: impl Fn(String) -> M + 'a,
) -> Element<'a, M> {
    Input::new(EntryKind::TableNumber, placeholder, value)
        .on_edit(move |value| edit(ungroup(value)))
        .view()
}

/// Keep long, ungrouped amounts visible while editing. Changes are live and
/// Enter, Escape or moving focus away returns to the formatted readout.
pub fn amount_editor<'a, M: Clone + 'a>(
    value: &str,
    id: Id,
    on_edit: impl Fn(String) -> M + 'a,
    finish: M,
) -> Element<'a, M> {
    let input = Input::new(EntryKind::Number, "", value)
        .width(EntryWidth::Fill)
        .id(id)
        .on_edit(move |value| on_edit(ungroup(value)))
        .on_submit(finish.clone())
        .view();
    focus::cancel_input(input, finish, focus::CancelInput::EscapeOrBlur)
}

/// An editable count beside its fixed goal. The goal is a reference, not a cap.
pub fn quantity_entry<'a, M: Clone + 'a>(
    value: &str,
    goal: u64,
    on_edit: impl Fn(String) -> M + 'a,
) -> Element<'a, M> {
    // Reserve half the cell for the goal. The input owns the whole hit area,
    // including the slash and goal, so either side starts editing the count.
    const WIDTH: f32 = QUANTITY_WIDTH;
    let suffix = container(theme::quantity(format!("/  {goal}")).color(theme::MUTED_TEXT))
        .padding(Padding::ZERO.left(WIDTH / 2.0 - 3.0))
        .width(WIDTH)
        .height(CONTROL)
        .align_y(Center);
    let input = text_input("0", value)
        .font(theme::FIGURES)
        .size(TextRole::Body.metrics().0)
        .line_height(Pixels(INPUT_LINE))
        .align_x(iced::Right)
        .padding(Padding::from([INPUT_INSET, UNIT]).right(WIDTH / 2.0 + GAP))
        .width(WIDTH)
        .on_input(move |value| on_edit(ungroup(value)))
        .style(|theme, status| {
            let mut style = number_style(theme, status);
            style.placeholder = style.value;
            style.background = match status {
                text_input::Status::Active => Color::TRANSPARENT,
                _ => theme.palette().text.scale_alpha(0.04),
            }
            .into();
            if !matches!(status, text_input::Status::Focused { .. }) {
                style.border.color = Color::TRANSPARENT;
            }
            style
        });
    stack![suffix, input].width(WIDTH).into()
}

/// Edit the number while the percentage unit remains outside the editable text.
pub fn draft_percentage<'a, M: Clone + 'a>(
    value: &str,
    id: Id,
    on_edit: Option<impl Fn(String) -> M + 'a>,
    commit: M,
    cancel: M,
) -> Element<'a, M> {
    draft_entry(EntryKind::Percentage, value, id, on_edit, commit, cancel)
}

fn draft_entry<'a, M: Clone + 'a>(
    kind: EntryKind,
    value: &str,
    id: Id,
    on_edit: Option<impl Fn(String) -> M + 'a>,
    commit: M,
    cancel: M,
) -> Element<'a, M> {
    let input = Input::new(kind, "", value).id(id);
    if let Some(edit) = on_edit {
        focus::cancel_input(
            input.on_edit(edit).on_submit(commit).view(),
            cancel,
            focus::CancelInput::EscapeOrBlur,
        )
    } else {
        input.view()
    }
}

fn search_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let alpha = match status {
        text_input::Status::Focused { .. } => 0.12,
        text_input::Status::Hovered => 0.09,
        text_input::Status::Disabled => 0.03,
        text_input::Status::Active => 0.065,
    };
    text_input::Style {
        background: Color::WHITE.scale_alpha(alpha).into(),
        border: Border {
            color: theme.palette().primary,
            width: f32::from(u8::from(matches!(
                status,
                text_input::Status::Focused { .. }
            ))),
            ..Border::default().rounded(CONTROL_RADIUS)
        },
        selection: theme.palette().primary.scale_alpha(0.2),
        ..input_style(theme, status)
    }
}

/// Pointer and keyboard use the same range, step and change action.
pub fn range<'a, M: Clone + 'a>(
    limits: RangeInclusive<f32>,
    value: f32,
    step: f32,
    on_change: Option<impl Fn(f32) -> M + 'a>,
) -> Element<'a, M> {
    let (start, end) = (*limits.start(), *limits.end());
    if let Some(on_change) = on_change
        && start.is_finite()
        && end.is_finite()
        && start < end
        && step.is_finite()
        && step > 0.0
    {
        let value = if value.is_finite() {
            value.clamp(start, end)
        } else {
            start
        };
        let decrease = on_change((value - step).max(start));
        let increase = on_change((value + step).min(end));
        return focus::adjust(
            slider(limits, value, on_change)
                .step(step)
                .height(RANGE_HEIGHT)
                .style(range_style)
                .into(),
            decrease,
            increase,
        );
    }
    container(
        container(Space::new().width(Fill).height(RAIL_HEIGHT)).style(|theme: &Theme| {
            container::Style::default()
                .background(theme.palette().text.scale_alpha(0.09))
                .border(Border::default().rounded(RAIL_HEIGHT / 2.0))
        }),
    )
    .center_y(RANGE_HEIGHT)
    .into()
}

/// Put percentages on the same 0–100 track while keeping values inside their bounds.
pub fn percent_range<'a, M: Clone + 'a>(
    value: f32,
    bounds: RangeInclusive<f32>,
    on_change: Option<impl Fn(f32) -> M + 'a>,
) -> Element<'a, M> {
    let start = *bounds.start();
    let end = *bounds.end();
    let enabled = valid_percentage_bounds(&bounds);
    let value = if enabled && value.is_finite() {
        value.clamp(start, end)
    } else {
        start
    };
    range(
        0.0..=100.0,
        value,
        1.0,
        on_change
            .filter(|_| enabled)
            .map(|on_change| move |value: f32| on_change(value.clamp(start, end))),
    )
}

pub(crate) fn valid_percentage_bounds(bounds: &RangeInclusive<f32>) -> bool {
    (0.0..=100.0).contains(bounds.start())
        && (*bounds.start()..=100.0).contains(bounds.end())
}

fn range_style(theme: &Theme, status: slider::Status) -> slider::Style {
    let palette = theme.palette();
    let (fill, thumb) = match status {
        slider::Status::Active => (0.52, 0.76),
        slider::Status::Hovered => (0.78, 1.0),
        slider::Status::Dragged => (1.0, 1.0),
    };
    slider::Style {
        rail: slider::Rail {
            backgrounds: (
                palette.primary.scale_alpha(fill).into(),
                palette.text.scale_alpha(0.14).into(),
            ),
            width: RAIL_HEIGHT,
            border: Border::default().rounded(RAIL_HEIGHT / 2.0),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 5.5 },
            background: palette.primary.scale_alpha(thumb).into(),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

fn number_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let mut style = input_style(theme, status);
    style.border.color = match status {
        text_input::Status::Focused { .. } => theme.palette().primary,
        text_input::Status::Hovered => theme.palette().text.scale_alpha(0.18),
        _ => theme.palette().text.scale_alpha(0.10),
    };
    style
}

fn input_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let palette = theme.palette();
    let mut style = text_input::default(theme, status);
    style.background = theme::chrome(theme).into();
    style.border.radius = CONTROL_RADIUS.into();
    style.placeholder = theme::MUTED_TEXT;
    style.icon = theme::MUTED_TEXT;
    if status != text_input::Status::Disabled {
        style.value = palette.text;
    }
    if matches!(status, text_input::Status::Focused { .. }) {
        style.border.color = palette.primary;
    }
    style
}
