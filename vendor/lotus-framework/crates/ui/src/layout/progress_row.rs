use std::num::NonZeroU32;

use iced::widget::{column, container, row, tooltip};
use iced::{Center, Element, Fill, Padding, Right};
use lotus_framework_core::theme::metrics::{CONTROL, GAP, PROGRESS_ROW_HEIGHT, UNIT};

use super::{SELECTION_INSET, text_stack};
use crate::icons::{GlyphSize, GlyphTone, Icon};
use crate::theme::TextRole;
use crate::typography::{self, ReadoutColor, ReadoutStyle};
use crate::{status, surfaces};

const READOUT_WIDTH: f32 = 30.0;
pub(super) const METADATA_HEIGHT: f32 = PROGRESS_ROW_HEIGHT - 12.0;

#[derive(Clone, Copy, Debug)]
pub enum ProgressValue<'a> {
    Goal {
        current: u32,
        target: NonZeroU32,
    },
    Remaining {
        count: NonZeroU32,
        /// The fraction completed, from zero to one.
        completion: f32,
    },
    Complete,
    Unavailable {
        reason: &'a str,
    },
}

/// Opt-in formatting; existing progress rows keep exact integer readouts.
#[derive(Clone, Copy, Debug, Default)]
pub enum ProgressReadoutFormat {
    #[default]
    Exact,
    Compact,
}

fn compact_number(value: u32) -> String {
    let (scale, suffix) = match value {
        1_000_000_000.. => (1_000_000_000_u64, "B"),
        1_000_000.. => (1_000_000, "M"),
        10_000.. => (1_000, "K"),
        _ => return value.to_string(),
    };
    let decimals = if u64::from(value) >= scale * 100 {
        0
    } else if u64::from(value) >= scale * 10 {
        1
    } else {
        2
    };
    let factor = 10_u64.pow(decimals);
    let scaled = (u64::from(value) * factor + scale / 2) / scale;
    let whole = scaled / factor;
    // Promote a rounded 1000-unit value before comparing goal display strings.
    if whole == 1000 {
        return match suffix {
            "K" => "1M".to_owned(),
            "M" => "1B".to_owned(),
            _ => format!("{whole}{suffix}"),
        };
    }
    let fraction = scaled % factor;
    if fraction == 0 {
        return format!("{whole}{suffix}");
    }
    let digits = format!("{fraction:0width$}", width = decimals as usize);
    format!("{whole}.{}{suffix}", digits.trim_end_matches('0'))
}

fn goal_readout(current: u32, target: u32, format: ProgressReadoutFormat) -> String {
    if matches!(format, ProgressReadoutFormat::Exact) {
        return format!("{current}/{target}");
    }
    let current_text = compact_number(current);
    let target_text = compact_number(target);
    // Rounded quantities must never imply completion while the exact goal is unfinished.
    let prefix = if current < target && current_text == target_text {
        "<"
    } else {
        ""
    };
    format!("{prefix}{current_text}/{target_text}")
}

/// A shared readout column measured from the values displayed together.
#[derive(Clone, Copy, Debug)]
pub struct ProgressReadoutColumn {
    width: f32,
    format: ProgressReadoutFormat,
}

impl ProgressReadoutColumn {
    pub fn new<'a>(
        values: impl IntoIterator<Item = ProgressValue<'a>>,
        format: ProgressReadoutFormat,
    ) -> Self {
        Self {
            format,
            width: values
                .into_iter()
                .map(|value| Readout::from_value(value, format).width())
                .fold(READOUT_WIDTH, f32::max),
        }
    }
}

fn text_readout_width(value: &str) -> f32 {
    // Large lists measure every goal before laying out the visible rows. Cache
    // the advances of the compact formatter's alphabet instead of shaping each row.
    static WIDTHS: std::sync::OnceLock<[f32; 128]> = std::sync::OnceLock::new();
    let widths = WIDTHS.get_or_init(|| {
        let mut widths = [0.0; 128];
        let role = TextRole::Number;
        let measure =
            |s| typography::measure(s, role.metrics().0, crate::theme::font(role));
        widths[usize::from(b'0')..=usize::from(b'9')].fill(measure("0"));
        for unit in ["/", ".", "<", "K", "M", "B"] {
            widths[usize::from(unit.as_bytes()[0])] = measure(unit);
        }
        widths
    });
    value
        .bytes()
        .map(|byte| widths[usize::from(byte)])
        .sum::<f32>()
        .ceil()
        .max(READOUT_WIDTH)
}

enum Readout<'a> {
    Number {
        label: String,
        exact: Option<(u32, NonZeroU32)>,
    },
    Complete,
    Unavailable(&'a str),
}

impl<'a> Readout<'a> {
    fn from_value(value: ProgressValue<'a>, format: ProgressReadoutFormat) -> Self {
        match value {
            ProgressValue::Goal { current, target } => Self::Number {
                label: goal_readout(current, target.get(), format),
                exact: matches!(format, ProgressReadoutFormat::Compact)
                    .then_some((current, target)),
            },
            ProgressValue::Remaining { count, .. } => Self::Number {
                label: count.to_string(),
                exact: None,
            },
            ProgressValue::Complete => Self::Complete,
            ProgressValue::Unavailable { reason } => Self::Unavailable(reason),
        }
    }

    fn width(&self) -> f32 {
        match self {
            Self::Number { label, .. } => text_readout_width(label),
            Self::Complete | Self::Unavailable(_) => READOUT_WIDTH,
        }
    }
}

pub struct ProgressRow<'a, M> {
    pub title: String,
    pub value: ProgressValue<'a>,
    pub color: ReadoutColor,
    pub selected: bool,
    pub context: Option<Element<'a, M>>,
}

/// Presentation options for a progress row. A shared column supplies both its
/// reserved width and its format.
#[must_use]
pub struct ProgressRowOptions<'a, M> {
    artwork: Option<Element<'a, M>>,
    format: ProgressReadoutFormat,
    column: Option<ProgressReadoutColumn>,
    known_track_only: bool,
    list_row: bool,
}

impl<M> Default for ProgressRowOptions<'_, M> {
    fn default() -> Self {
        Self {
            artwork: None,
            format: ProgressReadoutFormat::Exact,
            column: None,
            known_track_only: false,
            list_row: false,
        }
    }
}

impl<'a, M: 'a> ProgressRowOptions<'a, M> {
    pub fn artwork(mut self, artwork: impl Into<Element<'a, M>>) -> Self {
        self.artwork = Some(artwork.into());
        self
    }

    /// Use an intrinsic readout with this format.
    pub fn format(mut self, format: ProgressReadoutFormat) -> Self {
        self.format = format;
        self.column = None;
        self
    }

    pub fn column(mut self, column: ProgressReadoutColumn) -> Self {
        self.column = Some(column);
        self
    }

    /// Center the metadata on the standard list row and put the track at its foot.
    pub fn in_list_row(mut self) -> Self {
        self.list_row = true;
        self
    }

    /// Reserve track space while showing the bar only when progress is known.
    pub fn known_track(mut self) -> Self {
        self.known_track_only = true;
        self
    }
}

/// Compose artwork, formatting, and alignment without changing the row frame.
pub fn progress_row<'a, M: 'a>(
    entry: ProgressRow<'a, M>,
    options: ProgressRowOptions<'a, M>,
) -> Element<'a, M> {
    // Reusing a list position for a different objective must never animate
    // from the previous objective's value.
    let identity = (
        entry.title.clone(),
        match entry.value {
            ProgressValue::Goal { target, .. } => Some(target),
            _ => None,
        },
    );
    crate::interaction::scope(
        identity,
        progress_row_content(entry, options, 0.0, 0, RowFrame::Standalone),
    )
}

pub(super) fn progress_row_emphasis<'a, M: 'a>(
    entry: ProgressRow<'a, M>,
    options: ProgressRowOptions<'a, M>,
    emphasis: f32,
    gain: u32,
) -> Element<'a, M> {
    progress_row_content(entry, options, emphasis, gain, RowFrame::Tracker)
}

#[derive(Clone, Copy)]
enum RowFrame {
    Standalone,
    Tracker,
}

fn progress_row_content<'a, M: 'a>(
    entry: ProgressRow<'a, M>,
    options: ProgressRowOptions<'a, M>,
    emphasis: f32,
    gain: u32,
    frame: RowFrame,
) -> Element<'a, M> {
    let horizontal_inset = match frame {
        RowFrame::Standalone => SELECTION_INSET,
        RowFrame::Tracker => 0.0,
    };
    let passive = matches!(frame, RowFrame::Tracker)
        && options.artwork.is_none()
        && !options.list_row;
    let title = if matches!(entry.value, ProgressValue::Complete) {
        typography::ellipsized_tone(entry.title, TextRole::Body, GlyphTone::Muted)
    } else {
        typography::row_title(entry.title, entry.selected)
    };
    let artwork_row = options.artwork.is_some() && !options.list_row;
    let line_height = if passive {
        24.0
    } else if artwork_row {
        CONTROL
    } else {
        METADATA_HEIGHT
    };
    let mut metadata = row![].spacing(GAP).align_y(Center).height(line_height);
    if let Some(artwork) = options.artwork {
        metadata = metadata.push(artwork);
    }
    metadata = metadata.push(text_stack(title, None));
    if let Some(context) = entry.context {
        metadata = metadata.push(context);
    }
    let format = options
        .column
        .map_or(options.format, |column| column.format);
    let readout = if gain == 0 {
        Readout::from_value(entry.value, format)
    } else {
        Readout::Number {
            label: format!("+{gain}"),
            exact: None,
        }
    };
    let width = readout
        .width()
        .max(options.column.map_or(0.0, |column| column.width));
    let completion = match entry.value {
        ProgressValue::Goal { current, target } => Some(goal_fraction(current, target)),
        ProgressValue::Remaining { completion, .. } => Some(completion),
        ProgressValue::Complete => Some(1.0),
        ProgressValue::Unavailable { .. } => None,
    };
    let readout = render_readout(readout, width, entry.color, gain);
    let metadata = metadata.push(readout);
    let track = (!options.known_track_only || completion.is_some()).then(|| {
        match (frame, completion) {
            (RowFrame::Standalone, Some(value)) if value.is_finite() => {
                status::live_track(value, entry.color, options.list_row)
            }
            _ => status::progress_track_emphasis(completion, entry.color, emphasis),
        }
    });
    if options.list_row {
        return list_progress(super::row_content(metadata), track);
    }
    let Some(track) = track else {
        return container(metadata)
            .padding([0.0, horizontal_inset])
            .width(Fill)
            .center_y(PROGRESS_ROW_HEIGHT)
            .into();
    };
    if passive || artwork_row {
        // Center the whole group, including the track, within the row.
        return container(column![metadata, track].spacing(UNIT))
            .padding([0.0, horizontal_inset])
            .center_y(PROGRESS_ROW_HEIGHT)
            .width(Fill)
            .into();
    }
    container(column![metadata, track])
        .padding(
            Padding::ZERO
                .left(horizontal_inset)
                .right(horizontal_inset)
                .bottom(10.0),
        )
        .height(PROGRESS_ROW_HEIGHT)
        .width(Fill)
        .into()
}

fn render_readout<'a, M: 'a>(
    readout: Readout<'a>,
    width: f32,
    color: ReadoutColor,
    gain: u32,
) -> Element<'a, M> {
    match readout {
        Readout::Number { label, exact } => {
            let color = if gain == 0 {
                color
            } else {
                GlyphTone::Accent.into()
            };
            let value = container(typography::readout(&label, ReadoutStyle::Row, color))
                .width(width)
                .align_x(Right)
                .padding(Padding::ZERO.bottom(2));
            if let Some((current, target)) = exact {
                surfaces::help(
                    value,
                    format!("{current}/{target}"),
                    tooltip::Position::Left,
                )
            } else {
                value.into()
            }
        }
        Readout::Complete => surfaces::help(
            container(Icon::Check.glyph_with(GlyphSize::Large, GlyphTone::Success))
                .width(width)
                .align_x(Right),
            "Goal reached",
            tooltip::Position::Left,
        ),
        Readout::Unavailable(reason) => {
            container(status::unavailable(reason, TextRole::Number))
                .width(width)
                .align_x(Right)
                .into()
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn goal_fraction(current: u32, target: NonZeroU32) -> f32 {
    current.min(target.get()) as f32 / target.get() as f32
}

fn list_progress<'a, M: 'a>(
    line: Element<'a, M>,
    track: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let Some(track) = track else {
        return line;
    };
    iced::widget::stack![
        line,
        container(track)
            .padding([0.0, SELECTION_INSET])
            .height(Fill)
            .align_y(iced::Bottom)
    ]
    .into()
}
