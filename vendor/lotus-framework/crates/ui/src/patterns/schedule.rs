//! Schedule rows with aligned readouts and independent trailing actions.

use iced::widget::{button, column, container, image, row, tooltip};
use iced::{Center, ContentFit, Element, Fill, Right};
use lotus_framework_core::theme::metrics::{EVENT_ICON_SIZE, GAP, PANEL_RADIUS, ROW};

use super::briefing::ROW_ART;
use crate::icons::{GlyphSize, GlyphTone, Icon};
use crate::layout::{self, RowAction};
use crate::motion::Feedback;
use crate::typography::{self, ReadoutStyle};
use crate::{controls, surfaces, theme};

const CLOCK_WIDTH: f32 = 88.0;
const COUNTDOWN_WIDTH: f32 = 112.0;

pub struct Entry<'a, M> {
    pub title: &'a str,
    pub artwork: Option<image::Handle>,
    pub timing: Timing<'a, M>,
    pub action: controls::IconButton<M>,
}

pub enum Timing<'a, M> {
    Scheduled {
        clock: &'a str,
        active: bool,
        countdown: &'a str,
        tone: GlyphTone,
        detail: Option<&'a str>,
        edit: Option<EditTitle<'a, M>>,
    },
    Unscheduled {
        setup: RowAction<'a, M>,
    },
}

/// An editable schedule opens from its event title.
pub struct EditTitle<'a, M> {
    pub hint: &'a str,
    pub message: M,
}

/// The agenda owns artwork and aligned readouts. Lists separate entries with
/// `layout::RowDivider::Agenda` so the final event has no trailing rule.
pub fn entry<'a, M: Clone + 'a>(entry: Entry<'_, M>) -> Element<'a, M> {
    let active = matches!(&entry.timing, Timing::Scheduled { active: true, .. });
    let artwork: Element<'a, M> = match entry.artwork {
        Some(handle) => image(handle)
            .width(EVENT_ICON_SIZE)
            .height(EVENT_ICON_SIZE)
            .content_fit(ContentFit::Cover)
            .border_radius(PANEL_RADIUS)
            .into(),
        None => container(
            Icon::Clock.glyph_with(crate::icons::GlyphSize::Standard, GlyphTone::Muted),
        )
        .center_x(EVENT_ICON_SIZE)
        .center_y(EVENT_ICON_SIZE)
        .into(),
    };
    let content = row![artwork].spacing(GAP).align_y(Center);
    let content = match entry.timing {
        Timing::Scheduled {
            clock,
            countdown,
            tone,
            detail,
            edit,
            ..
        } => {
            let detail =
                detail.map(|text| typography::ellipsized(text, theme::TextRole::Caption));
            let copy: Element<'a, M> = match edit {
                Some(edit) => column![surfaces::help(
                    controls::link(entry.title, Some(edit.message)),
                    edit.hint,
                    tooltip::Position::Top,
                )]
                .extend(detail)
                .width(iced::Fill)
                .into(),
                None => {
                    layout::text_stack(typography::row_title(entry.title, false), detail)
                }
            };
            content
                .push(copy)
                .push(
                    container(typography::readout(
                        clock,
                        ReadoutStyle::Caption,
                        GlyphTone::Muted,
                    ))
                    .width(CLOCK_WIDTH)
                    .align_x(Right),
                )
                .push(layout::row_readout(countdown, tone, COUNTDOWN_WIDTH))
        }
        Timing::Unscheduled { setup } => content
            .push(layout::text_stack(
                typography::row_title(entry.title, false),
                None,
            ))
            .push(controls::Button::new(setup.label, setup.message).view()),
    };
    crate::motion::feedback(
        if active {
            "active"
        } else {
            ""
        },
        Feedback::Highlight,
        layout::event_row(
            content.push(entry.action.hint_position(tooltip::Position::Left).view()),
            false,
        ),
    )
}

/// A compact schedule entry. Use the same clock format throughout a schedule.
pub fn upcoming_row<'a, M: Clone + 'a>(
    clock: &str,
    artwork: Element<'a, M>,
    title: impl Into<String>,
    countdown: &str,
    tone: GlyphTone,
    on_press: Option<M>,
) -> Element<'a, M> {
    let disclosure = on_press
        .as_ref()
        .map(|_| iced::widget::Space::new().width(GlyphSize::Standard.dips()));
    let content = row![
        container(typography::tabular_caption(clock, GlyphTone::Muted))
            .width(if clock.chars().count() <= 5 {
                52
            } else {
                88
            })
            .clip(true),
        row![
            container(artwork).center(ROW_ART),
            container(typography::ellipsized(title, theme::TextRole::Body)).width(Fill),
            typography::readout(countdown, ReadoutStyle::Row, tone)
        ]
        .extend(disclosure.map(Element::from))
        .align_y(iced::Center)
        .spacing(GAP)
    ]
    .align_y(iced::Center);
    let line = container(content).height(ROW).align_y(iced::Center);
    if let Some(message) = on_press {
        let frame = button(line)
            .width(Fill)
            .padding([0.0, GAP])
            .style(|theme, state| controls::selection_style(false, theme, state));
        let arrow =
            container(Icon::ChevronRight.glyph_with(GlyphSize::Standard, GlyphTone::Muted))
                .width(Fill)
                .height(Fill)
                .align_x(Right)
                .align_y(Center)
                .padding([0.0, GAP]);
        container(iced::widget::hover(
            controls::action_button(frame, Some(message)),
            arrow,
        ))
        .padding([0.0, -GAP])
        .width(Fill)
        .into()
    } else {
        line.width(Fill).into()
    }
}
