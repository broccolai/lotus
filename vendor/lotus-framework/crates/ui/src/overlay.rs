//! Overlay widgets and editor decoration. The host supplies the window behavior.

mod editor;

use iced::widget::{Space, column, container, image, row};
use iced::{ContentFit, Element, Fill};
use lotus_framework_core::overlay::{
    COUNTDOWN_INSET, COUNTDOWN_ROW_GAP, COUNTDOWN_TILE_SIDE, CountdownLayout, STACK_INSET,
};
pub use lotus_framework_core::overlay::{
    EDITOR_EXIT_INSET, EDITOR_EXIT_SIDE, EDITOR_EXIT_WIDTH,
};
use lotus_framework_core::theme::metrics::{CONTROL, GAP, PANEL_RADIUS, UNIT};

pub use self::editor::{EditorScreen, editor_decoration, editor_exit};
use crate::{motion, status, surfaces, theme, typography};

/// A framed stack with the same inset and gap used by core's remaining-height calculation.
pub fn stack<'a, M: 'a>(
    content: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    surfaces::overlay_frame(
        column(content).spacing(GAP).width(Fill).height(Fill),
        STACK_INSET,
        None,
    )
}

const ART_SIZE: f32 = 36.0;

/// Full-bleed portraits carry more visual weight than cut-out symbols.
pub enum CountdownArt {
    Symbol(image::Handle),
    Portrait(image::Handle),
}

/// A fixed-size artwork tile with a tabular countdown below it.
pub fn countdown_tile<'a, M: 'a>(
    artwork: CountdownArt,
    countdown: &str,
    tone: status::Tone,
) -> Element<'a, M> {
    let (handle, side) = match artwork {
        CountdownArt::Symbol(handle) => (handle, ART_SIZE),
        CountdownArt::Portrait(handle) => (handle, CONTROL),
    };
    let artwork = image(handle)
        .width(side)
        .height(side)
        .content_fit(ContentFit::Contain)
        .border_radius(PANEL_RADIUS);
    let label = theme::quantity(countdown)
        .font(iced::Font {
            weight: iced::font::Weight::Semibold,
            ..theme::FIGURES
        })
        .line_height(iced::Pixels(theme::TextRole::Caption.metrics().1))
        .wrapping(iced::advanced::text::Wrapping::None)
        .style(move |theme| iced::widget::text::Style {
            color: Some(tone.glyph_tone().color(theme)),
        });
    // Key the acknowledgement to the status change, never to ticking digits.
    let key = if matches!(tone, status::Tone::Success) {
        "ready"
    } else {
        ""
    };
    let body = column![
        container(artwork).center(ART_SIZE),
        motion::feedback(key, motion::Feedback::Value, label.into())
    ]
    .spacing(UNIT)
    .align_x(iced::Center)
    .width(COUNTDOWN_TILE_SIDE);
    container(body)
        .width(COUNTDOWN_TILE_SIDE)
        .height(COUNTDOWN_TILE_SIDE)
        .align_y(iced::Center)
        .into()
}

/// Use the same artwork and timer when the native window can also fit a name.
pub fn event_tile<'a, M: 'a>(
    layout: CountdownLayout,
    artwork: image::Handle,
    label: &str,
    countdown: &str,
    tone: status::Tone,
) -> Element<'a, M> {
    if !layout.named() {
        return countdown_tile(CountdownArt::Symbol(artwork), countdown, tone);
    }
    let art = image(artwork)
        .width(ART_SIZE)
        .height(ART_SIZE)
        .content_fit(ContentFit::Contain);
    let text = column![
        typography::ellipsized_with_font(
            label,
            crate::theme::TextRole::Body,
            iced::Font {
                weight: iced::font::Weight::Semibold,
                ..crate::theme::BODY_FONT
            }
        ),
        typography::tabular_caption(countdown, tone.glyph_tone())
    ]
    .spacing(UNIT)
    .width(Fill);
    row![art, text]
        .align_y(iced::Center)
        .spacing(GAP)
        .width(layout.tile_width())
        .height(COUNTDOWN_TILE_SIDE)
        .into()
}

/// Derive native geometry and tile presentation from one snapshot of the feed.
pub fn adaptive_countdowns<'a, M: 'a, T>(
    maximum_width: f32,
    items: impl ExactSizeIterator<Item = T>,
    mut render: impl FnMut(CountdownLayout, T) -> Element<'a, M>,
) -> Element<'a, M> {
    let plan = CountdownLayout::adaptive(items.len(), maximum_width);
    countdown_grid(plan, items.map(|item| render(plan, item)).collect())
}

/// Lay out the exact plan used to size the native surface.
pub fn countdown_grid<'a, M: 'a>(
    layout: CountdownLayout,
    items: Vec<Element<'a, M>>,
) -> Element<'a, M> {
    let count = items.len();
    if count == 0 {
        return Space::new().into();
    }

    let [width, height] = layout.size();
    let mut items = items.into_iter();
    let rows = (0..count).step_by(layout.columns()).map(|_| {
        row(items.by_ref().take(layout.columns()))
            .spacing(layout.column_gap())
            .height(COUNTDOWN_TILE_SIDE)
            .align_y(iced::Center)
            .into()
    });
    let body = column(rows).spacing(COUNTDOWN_ROW_GAP);
    container(surfaces::overlay_frame(body, COUNTDOWN_INSET, None))
        .width(width)
        .height(height)
        .into()
}
