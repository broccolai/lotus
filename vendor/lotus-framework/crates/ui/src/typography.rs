//! Text geometry that depends on actual font metrics.

use iced::advanced::text::{self, Paragraph};
use iced::widget::{container, responsive, tooltip};
use iced::{Center, Color, Element, Fill, Font, Pixels, Size, Theme};
pub use lotus_framework_core::typography::{FONT_LICENSE, font_faces};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::icons::GlyphTone;
use crate::theme::{self, TextRole};

/// A compact control label that inherits the control's foreground color.
pub(crate) fn compact_label<'a, M: 'a>(
    label: impl Into<String>,
    size: f32,
    height: f32,
    alignment: iced::alignment::Horizontal,
) -> Element<'a, M> {
    let label = label.into();
    let font = theme::font(TextRole::Body);
    let width = measure(&label, size, font);
    let content = responsive(move |bounds| {
        let truncated = width > bounds.width;
        let visible = if truncated {
            truncate(&label, size, font, bounds.width)
        } else {
            label.clone()
        };
        let text = theme::body(visible)
            .size(size)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced);
        let content = container(text)
            .width(Fill)
            .height(Fill)
            .align_x(alignment)
            .align_y(Center)
            .clip(true);
        if truncated {
            crate::surfaces::help(content, label.as_str(), tooltip::Position::Bottom)
        } else {
            content.into()
        }
    });
    container(content).width(Fill).height(height).into()
}

/// Group an already rounded unsigned integer without changing its precision.
/// Pass non-numeric display values (such as a missing-value dash) through unchanged.
pub fn grouped_digits(digits: &str) -> String {
    if digits.len() <= 3 || !digits.bytes().all(|digit| digit.is_ascii_digit()) {
        return digits.to_owned();
    }
    let mut grouped = String::with_capacity(digits.len() + (digits.len() - 1) / 3);
    for (index, digit) in digits.bytes().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(char::from(digit));
    }
    grouped
}

pub fn label<'a, M: 'a>(value: impl Into<String>, role: TextRole) -> Element<'a, M> {
    theme::text(role, value).into()
}

pub fn ellipsized<'a, M: 'a>(label: impl Into<String>, role: TextRole) -> Element<'a, M> {
    ellipsized_with_font(label, role, theme::font(role))
}

/// A single-line row title. Selection changes the accent without changing text metrics.
pub fn row_title<'a, M: 'a>(label: impl Into<String>, selected: bool) -> Element<'a, M> {
    let tone = if selected {
        GlyphTone::Accent
    } else {
        GlyphTone::Text
    };
    measured_text(label, TextRole::Body, theme::BODY_FONT, Some(tone))
}

/// Use a named foreground tone on a label that needs ellipsis and a full-text tooltip.
pub fn ellipsized_tone<'a, M: 'a>(
    label: impl Into<String>,
    role: TextRole,
    tone: GlyphTone,
) -> Element<'a, M> {
    measured_text(label, role, theme::font(role), Some(tone))
}

pub(crate) fn ellipsized_with_font<'a, M: 'a>(
    label: impl Into<String>,
    role: TextRole,
    font: Font,
) -> Element<'a, M> {
    measured_text(label, role, font, None)
}

fn measured_text<'a, M: 'a>(
    label: impl Into<String>,
    role: TextRole,
    font: Font,
    tone: Option<GlyphTone>,
) -> Element<'a, M> {
    let label = label.into();
    let width = measure(&label, role.metrics().0, font);
    let text = responsive(move |size| {
        let truncated = width > size.width;
        let visible = if truncated {
            truncate(&label, role.metrics().0, font, size.width)
        } else {
            label.clone()
        };
        let mut text = theme::text(role, visible)
            .font(font)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced);
        if let Some(tone) = tone {
            text = text.style(move |theme| iced::widget::text::Style {
                color: Some(tone.color(theme)),
            });
        }
        let content = container(text).width(Fill).height(Fill).clip(true);
        if truncated {
            crate::surfaces::help(content, label.as_str(), tooltip::Position::Right)
        } else {
            content.into()
        }
    });
    container(text).width(Fill).height(role.metrics().1).into()
}

/// Font size and line height for a value whose digits must stay aligned.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadoutStyle {
    Body,
    Caption,
    Row,
    SummaryDetail,
    Summary,
}

impl ReadoutStyle {
    const fn role(self) -> TextRole {
        match self {
            Self::Caption | Self::SummaryDetail => TextRole::Caption,
            Self::Body => TextRole::Body,
            Self::Row => TextRole::Number,
            Self::Summary => TextRole::SummaryValue,
        }
    }
}

/// Use a theme tone for interface status or a fixed color for application data.
#[derive(Clone, Copy, Debug)]
pub enum ReadoutColor {
    Theme(GlyphTone),
    Fixed(Color),
}

impl ReadoutColor {
    pub(crate) fn resolve(self, theme: &Theme) -> Color {
        match self {
            Self::Theme(tone) => tone.color(theme),
            Self::Fixed(color) => color,
        }
    }
}

impl From<GlyphTone> for ReadoutColor {
    fn from(tone: GlyphTone) -> Self {
        Self::Theme(tone)
    }
}

impl From<Color> for ReadoutColor {
    fn from(color: Color) -> Self {
        Self::Fixed(color)
    }
}

/// Caption containing an amount or quantity alongside explanatory text.
pub fn quantity_caption<'a>(value: impl Into<String>) -> iced::widget::Text<'a> {
    theme::caption(value).font(theme::FIGURES)
}

/// Render a number, time, or countdown with equal-width digits.
pub fn readout<'a, M: 'a>(
    value: &str,
    style: ReadoutStyle,
    color: impl Into<ReadoutColor>,
) -> Element<'a, M> {
    tabular(value, style, Some(color.into()))
}

/// Use for discrete updates, never a ticking clock or an editable field.
pub fn live_readout<'a, M: 'a>(
    value: String,
    style: ReadoutStyle,
    color: impl Into<ReadoutColor>,
) -> Element<'a, M> {
    let content = readout(&value, style, color);
    crate::motion::feedback(value, crate::motion::Feedback::Value, content)
}

pub fn tabular_number<'a, M: 'a>(value: &str) -> Element<'a, M> {
    tabular(value, ReadoutStyle::Row, None)
}

pub(crate) fn tabular_caption<'a, M: 'a>(value: &str, tone: GlyphTone) -> Element<'a, M> {
    readout(value, ReadoutStyle::Caption, tone)
}

fn tabular<'a, M: 'a>(
    value: &str,
    style: ReadoutStyle,
    color: Option<ReadoutColor>,
) -> Element<'a, M> {
    let role = style.role();
    let line_height = match style {
        ReadoutStyle::SummaryDetail => TextRole::SummaryValue.metrics().1,
        _ => role.metrics().1,
    };
    let mut text = theme::text(role, value)
        .font(Font {
            weight: theme::font(role).weight,
            ..theme::FIGURES
        })
        .line_height(Pixels(line_height))
        .wrapping(text::Wrapping::None);
    if let Some(color) = color {
        text = text.style(move |theme| iced::widget::text::Style {
            color: Some(color.resolve(theme)),
        });
    }
    text.into()
}

pub(crate) fn fit(label: &str, size: f32, font: Font, width: f32) -> String {
    if measure(label, size, font) <= width {
        return label.to_owned();
    }
    truncate(label, size, font, width)
}

fn truncate(label: &str, size: f32, font: Font, width: f32) -> String {
    if label.is_empty() || measure("…", size, font) > width {
        return String::new();
    }

    let boundaries = label
        .grapheme_indices(true)
        .map(|(offset, _)| offset)
        .collect::<Vec<_>>();
    let mut lower = 0;
    let mut upper = boundaries.len() - 1;
    while lower < upper {
        let middle = (lower + upper).div_ceil(2);
        if measure(&format!("{}…", &label[..boundaries[middle]]), size, font) <= width {
            lower = middle;
        } else {
            upper = middle - 1;
        }
    }
    format!("{}…", &label[..boundaries[lower]])
}

pub(crate) fn measure(label: &str, size: f32, font: Font) -> f32 {
    type TextParagraph = <iced::Renderer as text::Renderer>::Paragraph;
    TextParagraph::with_text(text::Text {
        content: label,
        bounds: Size::new(f32::MAX, size * 2.0),
        size: Pixels(size),
        line_height: text::LineHeight::Relative(1.2),
        font,
        align_x: text::Alignment::Left,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    })
    .min_width()
}
