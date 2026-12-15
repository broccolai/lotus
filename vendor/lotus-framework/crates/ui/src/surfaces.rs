//! Material and spacing for utility surfaces.

use std::time::Duration;

use iced::widget::{container, tooltip};
use iced::{Border, Color, Element, Rectangle, Size, Theme};
use lotus_framework_core::theme::metrics::{
    CONTROL_RADIUS, GAP, INSET, PANEL_RADIUS, RAIL_TARGET, RAIL_WIDTH, SMALL_RADIUS, UNIT,
    WORKSPACE_FRAME_INSET, inset_radius,
};

use crate::theme;

const HELP_TEXT_WIDTH: f32 = 320.0;
pub(crate) const MENU_INSET: f32 = UNIT;
pub(crate) const MENU_RADIUS: f32 = CONTROL_RADIUS;
pub(crate) const MENU_ITEM_RADIUS: f32 = inset_radius(MENU_RADIUS, MENU_INSET);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PanelWidth {
    /// A short list of utility actions.
    Narrow,
    Compact,
    #[default]
    Standard,
    Wide,
    /// A palette or other visual editor anchored in a settings workspace.
    Editor,
}

impl PanelWidth {
    pub const fn dips(self) -> f32 {
        match self {
            Self::Narrow => 176.0,
            Self::Compact => 240.0,
            Self::Standard => 304.0,
            Self::Wide => 360.0,
            Self::Editor => 384.0,
        }
    }
}

pub(crate) fn popover<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    width: PanelWidth,
) -> Element<'a, M> {
    panel(content, width, GAP, PANEL_RADIUS)
}

pub(crate) fn menu<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    width: PanelWidth,
) -> Element<'a, M> {
    panel(content, width, MENU_INSET, MENU_RADIUS)
}

pub(crate) fn dialog<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    width: PanelWidth,
) -> Element<'a, M> {
    panel(content, width, INSET, PANEL_RADIUS)
}

fn panel<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    width: PanelWidth,
    inset: f32,
    radius: f32,
) -> Element<'a, M> {
    container(content)
        .padding(inset)
        .width(width.dips())
        .style(move |theme| solid(theme, radius))
        .into()
}

pub fn overlay<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    opacity: f32,
) -> Element<'a, M> {
    overlay_frame(content, GAP, Some(opacity))
}

pub(crate) fn overlay_frame<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    inset: f32,
    opacity: Option<f32>,
) -> Element<'a, M> {
    let content = container(content).padding(inset);
    let layers: Element<'a, M> = if opacity.is_some() {
        content.into()
    } else {
        iced::widget::stack![crate::desktop::grain::rounded(PANEL_RADIUS), content].into()
    };
    container(layers)
        .style(move |theme: &Theme| {
            let background = theme::reading_background(theme);
            theme::window_surface(theme)
                .background(Color {
                    a: opacity.map_or(background.a, |alpha| alpha.clamp(0.0, 1.0)),
                    ..background
                })
                .border(Border::default().rounded(PANEL_RADIUS))
        })
        .clip(true)
        .into()
}

pub fn help<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    label: impl Into<String>,
    position: tooltip::Position,
) -> Element<'a, M> {
    hint(content, label, position, Duration::from_millis(650))
}

/// Short names for otherwise unlabelled actions appear before explanatory help.
pub(crate) fn action_hint<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    label: impl Into<String>,
    position: tooltip::Position,
) -> Element<'a, M> {
    hint(content, label, position, Duration::from_millis(380))
}

fn hint<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    label: impl Into<String>,
    position: tooltip::Position,
    delay: Duration,
) -> Element<'a, M> {
    let label = theme::caption(label)
        .wrapping(iced::advanced::text::Wrapping::WordOrGlyph)
        .style(|theme: &Theme| iced::widget::text::Style {
            color: Some(theme.palette().text),
        });
    let label = container(label).max_width(HELP_TEXT_WIDTH);
    tooltip(content, label, position)
        .padding(6)
        .gap(6)
        .delay(delay)
        .style(|theme| solid(theme, SMALL_RADIUS))
        .into()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Alignment {
    Leading,
    Trailing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
    Above,
    Below,
}

/// Fits a panel inside the caller's usable area and flips it when the other side fits better.
pub fn anchored_bounds(
    anchor: Rectangle,
    area: Rectangle,
    desired: Size,
    align: Alignment,
    preferred: Side,
) -> Rectangle {
    let horizontal_inset = (area.width / 2.0).min(GAP);
    let vertical_inset = (area.height / 2.0).min(GAP);
    let left = area.x + horizontal_inset;
    let width = desired.width.min(area.width - 2.0 * horizontal_inset);
    let top = area.y + vertical_inset;
    let bottom = top + area.height - 2.0 * vertical_inset;
    let above_edge = (anchor.y - UNIT).clamp(top, bottom);
    let below_edge = (anchor.y + anchor.height + UNIT).clamp(top, bottom);
    let above = above_edge - top;
    let below = bottom - below_edge;
    let side = match preferred {
        Side::Above if above >= desired.height => Side::Above,
        Side::Below if below >= desired.height => Side::Below,
        _ if above > below => Side::Above,
        _ => Side::Below,
    };
    let (y, height) = match side {
        Side::Above => {
            let height = desired.height.min(above);
            (above_edge - height, height)
        }
        Side::Below => (below_edge, desired.height.min(below)),
    };
    let x = match align {
        Alignment::Leading => anchor.x,
        Alignment::Trailing => anchor.x + anchor.width - width,
    };
    let right = left + (area.width - 2.0 * horizontal_inset - width);
    Rectangle {
        x: x.clamp(left, right),
        y,
        width,
        height,
    }
}

/// Places a rail utility panel beside its trigger, inset inside the main workspace.
pub fn rail_popover_bounds(anchor: Rectangle, area: Rectangle, desired: Size) -> Rectangle {
    let frame_clearance = WORKSPACE_FRAME_INSET + INSET;
    let inset = (area.height / 2.0).min(frame_clearance);
    let available_height = area.height - 2.0 * inset;
    let height = desired.height.min(available_height);
    let top = area.y + inset;
    let right = area.x + area.width - frame_clearance.min(area.width / 2.0);
    let rail_margin = (RAIL_WIDTH - RAIL_TARGET) / 2.0;
    let x = (anchor.x + anchor.width + rail_margin + INSET).min(right);

    Rectangle {
        x,
        y: (anchor.center_y() - height / 2.0).clamp(top, top + (available_height - height)),
        width: desired.width.min(right - x),
        height,
    }
}

pub(crate) fn solid(theme: &Theme, radius: f32) -> container::Style {
    theme::window_surface(theme)
        .background(theme::chrome(theme))
        .border(Border::default().rounded(radius))
}
