//! Shared constructors for controls and screen patterns.
use iced::Element;
use iced::widget::{Id, container};
use lotus_framework_core::theme::metrics::{GAP, UNIT};

use crate::controls::{self, ActionHeight, Segment};
use crate::icons::Icon;
use crate::theme::TextRole;
use crate::{settings, theme, typography, workspace};

pub fn section<'a, T: Copy + Eq + 'static, L: Into<String>, M: Clone + 'a>(
    title: &'static str,
    destinations: impl ExactSizeIterator<Item = (T, L)>,
    selected: T,
    navigate: impl Fn(T) -> M,
    page: Element<'a, M>,
) -> Element<'a, M> {
    workspace::section_navigation(
        title,
        Segment::options(destinations, selected, navigate),
        crate::interaction::scope(selected, page),
    )
}

pub fn choices<'a, T: Copy + Eq, L: Into<String>, M: Clone + 'a, const N: usize>(
    options: [(T, L); N],
    selected: T,
    select: impl Fn(T) -> M,
) -> Element<'a, M> {
    segments(Segment::options(options, selected, select))
}

/// Use segments directly for dynamic lists or individually disabled options.
pub fn segments<'a, M: Clone + 'a>(
    choices: impl IntoIterator<Item = Segment<M>>,
) -> Element<'a, M> {
    controls::segments(choices, ActionHeight::Regular)
}

/// Compact placement of the same animated track as toolbar choices.
pub fn menu_segments<'a, M: Clone + 'a>(
    choices: impl IntoIterator<Item = Segment<M>>,
) -> Element<'a, M> {
    controls::segments(choices, ActionHeight::Compact)
}

/// Reserve equal slots based on the widest label, independent of selection.
/// Long labels keep the standard segment's clipping and full-text tooltip.
pub fn choice_strip<'a, T: Copy + Eq, L: Into<String>, M: Clone + 'a, const N: usize>(
    options: [(T, L); N],
    selected: T,
    select: impl Fn(T) -> M,
) -> Element<'a, M> {
    let items =
        options.map(|(key, label)| Segment::new(label, key == selected, Some(select(key))));
    let widest = items
        .iter()
        .map(|item| label_width(&item.label))
        .fold(0.0, f32::max);
    let slot = (widest + 4.0 * GAP).clamp(76.0, 112.0);
    let width = items.iter().fold(0.0, |width, _| width + slot);
    container(segments(items)).width(width).into()
}

pub fn search<'a, M: Clone + 'a>(
    placeholder: &str,
    value: &str,
    id: Id,
    edit: impl Fn(String) -> M + 'a,
) -> workspace::SearchToolbar<'a, M> {
    workspace::SearchToolbar::new(placeholder, value, id, edit)
}

/// Only the passive glyph animates. Reset feedback when the row changes identity.
pub fn toggle_indicator<'a, K: Clone + Eq + 'static, M: 'a>(
    key: K,
    icons: [Icon; 2],
    selected: bool,
) -> Element<'a, M> {
    use crate::icons::{GlyphSize, GlyphTone};
    let (icon, tone) = if selected {
        (icons[1], GlyphTone::Accent)
    } else {
        (icons[0], GlyphTone::Muted)
    };
    crate::interaction::scope(
        key,
        crate::motion::feedback(
            if selected {
                "on"
            } else {
                ""
            },
            crate::motion::Feedback::Settle,
            icon.glyph_with(GlyphSize::Standard, tone),
        ),
    )
}

/// One selectable artwork row. The trailing value is passive.
pub fn activity_row<'a, M: Clone + 'a>(
    row: crate::layout::ActivityRow<'a, M>,
) -> Element<'a, M> {
    let crate::layout::ActivityRow {
        artwork,
        title,
        subtitle,
        value,
        completed,
        selected,
        message,
    } = row;
    let art = crate::motion::feedback(
        if completed {
            "done"
        } else {
            ""
        },
        crate::motion::Feedback::Completion,
        artwork,
    );
    let label = crate::layout::text_stack(
        theme::body(title),
        Some(theme::caption(subtitle).into()),
    );
    let line = crate::layout::actions([art, label, value]);
    crate::layout::ListRow::new(crate::layout::event_row(line, false), Some(message))
        .framed()
        .selected(selected)
        .view()
}

/// Start a switch with a shared animated indicator.
pub fn switch<'a, M: Clone>(
    label: impl Into<String>,
    value: bool,
    message: impl Into<Option<M>>,
) -> settings::Switch<'a, M> {
    settings::Switch::new(label, value, message.into())
}

pub(crate) fn label_width(label: &str) -> f32 {
    let role = TextRole::Body;
    let width = typography::measure(label, role.metrics().0, theme::font(role));
    (width / UNIT).ceil() * UNIT
}
