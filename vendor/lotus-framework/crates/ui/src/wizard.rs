//! A single-column flow with a fixed navigation footer.

use iced::widget::{column, container};
use iced::{Center, Element, Fill, Padding};

use crate::controls::{ActionWidth, Button};
use crate::{layout, settings, status, theme};

const STEP_WIDTH: f32 = 520.0;

#[derive(Clone, Copy)]
pub struct Step<'a> {
    pub title: &'a str,
    pub detail: &'a str,
    /// One-based current step and total. Omit for a standalone completion screen.
    pub position: Option<(u16, u16)>,
}

pub struct Navigation<'a, M> {
    pub primary_label: &'a str,
    pub primary: Option<M>,
    pub back: Option<M>,
    pub cancel: Option<M>,
}

pub fn view<'a, M: Clone + 'a>(
    step: Step<'_>,
    content: impl Into<Element<'a, M>>,
    navigation: Navigation<'_, M>,
    feedback: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let mut header =
        column![theme::heading(step.title), theme::body(step.detail)].spacing(theme::GAP);
    if let Some((current, total)) = step.position.filter(|(_, total)| *total > 1) {
        let current = current.clamp(1, total);
        header = header
            .push(theme::caption(format!("Step {current} of {total}")))
            .push(status::progress(0.0..=f32::from(total), f32::from(current)));
    }
    let body = column![header, content.into()].spacing(theme::INSET);
    let primary = Button::new(navigation.primary_label, navigation.primary)
        .primary()
        .width(ActionWidth::Dialog)
        .view();
    let actions = std::iter::once(primary).chain(
        [("Back", navigation.back), ("Cancel", navigation.cancel)]
            .into_iter()
            .filter_map(|(label, message)| {
                Some(
                    Button::new(label, Some(message?))
                        .width(ActionWidth::Footer)
                        .view(),
                )
            }),
    );
    let page = container(settings::page_with_footer(
        body,
        layout::actions(actions),
        feedback,
    ))
    .max_width(STEP_WIDTH)
    .width(Fill)
    .height(Fill);
    container(page)
        .padding(Padding::from(theme::INSET))
        .width(Fill)
        .height(Fill)
        .align_x(Center)
        .into()
}
