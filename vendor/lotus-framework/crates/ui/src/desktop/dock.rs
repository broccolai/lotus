//! Bottom navigation with a centered set of destinations and fixed utility edges.

use iced::widget::{Id, Space, button, column, container, row, svg, tooltip};
use iced::{Border, Center, Color, Element, Fill, Padding, Theme};
use lotus_framework_core::theme::metrics::{GAP, INSET, RAIL_TARGET, UNIT};

use super::{Brand, RailItem, indicator};
use crate::controls::{self, ButtonStyle};
use crate::{focus, surfaces, theme};

pub(crate) const HEIGHT: f32 = 60.0;
const DESTINATION_ICON: f32 = 20.0;
const EXPANDED_TARGET: f32 = 104.0;

pub struct Dock<M> {
    brand: Brand<M>,
    home_selected: bool,
    destinations: Vec<RailItem<M>>,
    utilities: Vec<RailItem<M>>,
}

impl<M> Dock<M> {
    pub fn new(
        brand: Brand<M>,
        home_selected: bool,
        destinations: impl IntoIterator<Item = RailItem<M>>,
    ) -> Self {
        Self {
            brand,
            home_selected,
            destinations: destinations.into_iter().collect(),
            utilities: Vec::new(),
        }
    }

    #[must_use]
    pub fn utilities(mut self, utilities: impl IntoIterator<Item = RailItem<M>>) -> Self {
        self.utilities = utilities.into_iter().collect();
        self
    }
}

pub(super) fn workspace<'a, M: Clone + 'a>(
    dock: Dock<M>,
    content: Element<'a, M>,
) -> Element<'a, M> {
    let mark = svg(dock.brand.mark)
        .width(DESTINATION_ICON)
        .height(DESTINATION_ICON)
        .style(move |theme: &Theme, _| svg::Style {
            color: Some(destination_color(theme, dock.home_selected)),
        });
    let brand = destination(
        dock.brand.id,
        mark.into(),
        "Home".into(),
        dock.home_selected,
        dock.brand.on_home,
    );
    let destinations =
        row([brand]
            .into_iter()
            .chain(dock.destinations.into_iter().map(|item| {
                let glyph = item_glyph(&item, DESTINATION_ICON);
                destination(item.id, glyph, item.label, item.selected, item.on_press)
            })))
        .spacing(GAP);
    let utilities = row(dock.utilities.into_iter().map(item_view)).spacing(UNIT);
    let bar = container(
        row![
            Space::new().width(Fill),
            destinations,
            container(utilities).width(Fill).align_x(iced::Right),
        ]
        .align_y(Center)
        .spacing(GAP),
    )
    .padding(Padding::ZERO.left(INSET).right(INSET))
    .height(HEIGHT)
    .width(Fill)
    .align_y(Center)
    .style(|theme| {
        container::Style::default().background(Color {
            a: 0.86,
            ..theme::chrome(theme)
        })
    });
    theme::window(column![content, bar].width(Fill).height(Fill))
}

fn destination<'a, M: Clone + 'a>(
    id: &'static str,
    glyph: Element<'a, M>,
    label: String,
    selected: bool,
    message: M,
) -> Element<'a, M> {
    if selected {
        let body = row![glyph, item_label(label, true)]
            .spacing(GAP)
            .align_y(Center);
        return action(
            id,
            container(body).center_x(EXPANDED_TARGET).into(),
            true,
            message,
        );
    }
    compact_action(id, glyph, label, false, message)
}

fn destination_color(theme: &Theme, highlighted: bool) -> Color {
    if highlighted {
        theme.palette().primary
    } else {
        theme::MUTED_TEXT
    }
}

fn item_glyph<'a, M: 'a>(item: &RailItem<M>, size: f32) -> Element<'a, M> {
    let highlighted = item.selected || item.accented;
    let glyph = item
        .icon
        .tinted(size, move |theme| destination_color(theme, highlighted));
    indicator::view(glyph.into(), item.indicator)
}

fn item_label(label: String, selected: bool) -> iced::widget::Text<'static> {
    theme::body(label).style(move |theme: &Theme| iced::widget::text::Style {
        color: Some(destination_color(theme, selected)),
    })
}

fn item_view<'a, M: Clone + 'a>(item: RailItem<M>) -> Element<'a, M> {
    let glyph = item_glyph(&item, 18.0);
    compact_action(item.id, glyph, item.label, item.selected, item.on_press)
}

fn compact_action<'a, M: Clone + 'a>(
    id: &'static str,
    glyph: Element<'a, M>,
    label: String,
    selected: bool,
    message: M,
) -> Element<'a, M> {
    surfaces::action_hint(
        action(
            id,
            container(glyph).center_x(RAIL_TARGET).into(),
            selected,
            message,
        ),
        label,
        tooltip::Position::Top,
    )
}

fn action<'a, M: Clone + 'a>(
    id: &'static str,
    content: Element<'a, M>,
    selected: bool,
    message: M,
) -> Element<'a, M> {
    let underline =
        container(Space::new().width(12).height(2)).style(move |theme: &Theme| {
            let style = container::Style::default().border(Border::default().rounded(1));
            if selected {
                style.background(theme.palette().primary)
            } else {
                style
            }
        });
    let content = container(
        column![container(content).center_y(RAIL_TARGET - 6.0), underline,].align_x(Center),
    )
    .center_y(RAIL_TARGET);
    let control =
        button(content)
            .padding(0)
            .on_press(message.clone())
            .style(move |theme, status| {
                controls::button_style(ButtonStyle::Selection(selected), theme, status)
            });
    focus::named_action(control.into(), message, Some(Id::new(id)))
}
