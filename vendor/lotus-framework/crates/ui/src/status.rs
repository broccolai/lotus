//! Visual roles for status, missing data and progress.
mod ring;

use std::ops::RangeInclusive;

use iced::widget::{canvas, column, container, progress_bar, row, tooltip};
use iced::{Border, Element, Fill, Padding, Point, Size, Theme};
use lotus_framework_core::theme::metrics::{GAP, UNIT};
pub use ring::progress_ring;

use crate::icons::{GlyphSize, GlyphTone, Icon};
use crate::theme::{self, TextRole};
use crate::typography::ReadoutColor;

/// A short, discrete scale. An unknown rating reserves its width and shows a dash.
pub fn rating<'a, M: 'a>(value: Option<u8>, steps: u8) -> Element<'a, M> {
    let Some(value) = value.filter(|value| steps > 0 && *value <= steps) else {
        let width = (f32::from(steps) * 2.0 * UNIT - UNIT).max(UNIT);
        return container(theme::caption("—"))
            .center_x(width)
            .center_y(20)
            .into();
    };
    container(
        row((0..steps).map(|index| {
            container(iced::widget::Space::new())
                .width(UNIT)
                .height(UNIT)
                .style(move |theme: &iced::Theme| {
                    let alpha = if index < value {
                        0.92
                    } else {
                        0.16
                    };
                    container::Style::default()
                        .background(theme.palette().text.scale_alpha(alpha))
                        .border(Border::default().rounded(UNIT / 2.0))
                })
                .into()
        }))
        .spacing(UNIT),
    )
    .center_y(20)
    .into()
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Tone {
    #[default]
    Neutral,
    Success,
    Attention,
}

impl Tone {
    pub(crate) const fn glyph_tone(self) -> GlyphTone {
        match self {
            Self::Neutral => GlyphTone::Muted,
            Self::Success => GlyphTone::Success,
            Self::Attention => GlyphTone::Attention,
        }
    }
}

/// Standard meaning, icon and color for application feedback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Waiting,
    Saved,
    Success,
    Attention,
}

impl Kind {
    const fn presentation(self) -> (Icon, Tone) {
        match self {
            Self::Waiting => (Icon::Clock, Tone::Neutral),
            Self::Saved => (Icon::Profile, Tone::Neutral),
            Self::Success => (Icon::Check, Tone::Success),
            Self::Attention => (Icon::Warning, Tone::Attention),
        }
    }
}

/// Center a quiet explanation in an otherwise empty pane or comparison slot.
pub fn placeholder<'a, M: 'a>(
    icon: Icon,
    title: impl Into<String>,
    detail: Option<String>,
) -> Element<'a, M> {
    let mark = container(icon.glyph_with(GlyphSize::Large, GlyphTone::Accent))
        .center(48)
        .style(|theme: &iced::Theme| {
            container::Style::default()
                .background(theme.palette().primary.scale_alpha(0.08))
                .border(Border::default().rounded(24))
        });
    let title = theme::heading(title).center().width(Fill);
    let mut copy = column![title].spacing(UNIT);
    if let Some(detail) = detail {
        copy = copy.push(theme::caption(detail).width(Fill).center());
    }
    let body = column![mark, copy]
        .align_x(iced::Center)
        .spacing(2.0 * GAP)
        .max_width(360);
    container(body).padding(2.0 * GAP).center(Fill).into()
}

/// Semantic feedback with a stable icon and optional secondary content.
#[must_use]
pub struct Notice<'a, M> {
    kind: Kind,
    title: String,
    description: Option<String>,
    follow_up: Option<Element<'a, M>>,
}

impl<'a, M: 'a> Notice<'a, M> {
    pub fn new(kind: Kind, title: impl Into<String>) -> Self {
        Self {
            kind,
            title: title.into(),
            description: None,
            follow_up: None,
        }
    }
    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }
    pub fn action(mut self, action: impl Into<Element<'a, M>>) -> Self {
        self.follow_up = Some(action.into());
        self
    }
    pub fn view(self) -> Element<'a, M> {
        let (icon, tone) = self.kind.presentation();
        feedback(
            tone,
            Some(icon),
            self.title,
            self.description,
            self.follow_up,
        )
    }
}

impl<'a, M: 'a> From<Notice<'a, M>> for Element<'a, M> {
    fn from(value: Notice<'a, M>) -> Self {
        value.view()
    }
}

pub fn detail<'a, M: 'a>(
    tone: Tone,
    icon: Option<Icon>,
    title: impl Into<String>,
    detail: Option<String>,
) -> Element<'a, M> {
    feedback(tone, icon, title, detail, None)
}

/// A compact utility status with one supporting line and an independent close action.
pub fn compact_notice<'a, M: Clone + 'a>(
    tone: Tone,
    title: impl Into<String>,
    description: impl Into<String>,
    on_close: M,
) -> Element<'a, M> {
    let icon = match tone {
        Tone::Success => Icon::Check,
        Tone::Attention => Icon::Warning,
        Tone::Neutral => Icon::Clock,
    };
    let text = column![
        crate::layout::section_heading(title),
        theme::caption(description)
    ]
    .spacing(UNIT)
    .width(Fill);
    container(
        row![
            icon.glyph_with(GlyphSize::Standard, tone.glyph_tone()),
            text,
            crate::controls::IconButton::new(Icon::Close, on_close)
                .hint("Close")
                .view(),
        ]
        .spacing(GAP)
        .align_y(iced::Center),
    )
    .padding([UNIT, GAP])
    .into()
}

fn feedback<'a, M: 'a>(
    tone: Tone,
    icon: Option<Icon>,
    title: impl Into<String>,
    description: Option<String>,
    follow_up: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let tone = tone.glyph_tone();
    let label = theme::body(title).style(move |theme| iced::widget::text::Style {
        color: Some(tone.color(theme)),
    });
    let mut text = column![label].spacing(UNIT).width(Fill);
    if let Some(description) = description.filter(|text| !text.trim().is_empty()) {
        text = text.push(theme::caption(description));
    }
    if let Some(follow_up) = follow_up {
        text = text.push(follow_up);
    }
    if let Some(icon) = icon {
        let top = (TextRole::Body.metrics().1 - GlyphSize::Standard.dips()) / 2.0;
        row![
            container(icon.glyph_with(GlyphSize::Standard, tone))
                .padding(Padding::ZERO.top(top)),
            text,
        ]
        .spacing(GAP)
        .into()
    } else {
        text.into()
    }
}

pub fn unavailable<'a, M: 'a>(reason: impl Into<String>, role: TextRole) -> Element<'a, M> {
    crate::surfaces::help(
        theme::text(role, "—").color(theme::MUTED_TEXT),
        reason,
        tooltip::Position::Bottom,
    )
}

pub fn progress<'a, M: 'a>(range: RangeInclusive<f32>, value: f32) -> Element<'a, M> {
    progress_bar(range, value).girth(UNIT).into()
}

/// A slim, passive completion track. Missing or invalid data leaves the rail visible.
pub fn progress_track<'a, M: 'a>(
    completion: Option<f32>,
    color: impl Into<ReadoutColor>,
) -> Element<'a, M> {
    progress_track_emphasis(completion, color.into(), 0.0)
}

const TRACK_HEIGHT: f32 = 2.0;
const TRACK_ALPHA: f32 = 0.75;
const TROUGH_ALPHA: f32 = 0.10;

pub(crate) fn live_track<'a, M: 'a>(
    value: f32,
    color: ReadoutColor,
    list_row: bool,
) -> Element<'a, M> {
    let track = crate::motion::Indicator {
        target: Some(value.clamp(0.0, 1.0)),
        paint: move |frame: &mut canvas::Frame,
                     theme: &Theme,
                     size: Size,
                     fraction: f32| {
            let ink = color.resolve(theme);
            if list_row {
                let radius = size.height / 2.0;
                let rail =
                    canvas::Path::rounded_rectangle(Point::ORIGIN, size, radius.into());
                frame.fill(&rail, ink.scale_alpha(0.2));
                let width = size.width * fraction;
                if width > 0.0 {
                    let bar = canvas::Path::rounded_rectangle(
                        Point::ORIGIN,
                        Size::new(width, size.height),
                        radius.min(width / 2.0).into(),
                    );
                    frame.fill(&bar, ink);
                }
                return;
            }
            frame.fill_rectangle(Point::ORIGIN, size, ink.scale_alpha(TROUGH_ALPHA));
            let filled = Size::new(size.width * fraction, size.height);
            frame.fill_rectangle(Point::ORIGIN, filled, ink.scale_alpha(TRACK_ALPHA));
        },
    };
    canvas(track)
        .width(Fill)
        .height(if list_row {
            UNIT
        } else {
            TRACK_HEIGHT
        })
        .into()
}

pub(crate) fn progress_track_emphasis<'a, M: 'a>(
    completion: Option<f32>,
    color: ReadoutColor,
    emphasis: f32,
) -> Element<'a, M> {
    let completion = completion.filter(|value| value.is_finite()).unwrap_or(0.0);
    progress_bar(0.0..=1.0, completion)
        .girth(TRACK_HEIGHT)
        .length(Fill)
        .style(move |theme| {
            let color = color.resolve(theme);
            progress_bar::Style {
                background: color.scale_alpha(TROUGH_ALPHA).into(),
                bar: color
                    .scale_alpha(
                        TRACK_ALPHA + (1.0 - TRACK_ALPHA) * emphasis.clamp(0.0, 1.0),
                    )
                    .into(),
                border: Border::default(),
            }
        })
        .into()
}
