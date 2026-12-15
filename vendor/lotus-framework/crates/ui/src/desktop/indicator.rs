use iced::widget::{canvas, container, stack};
use iced::{Element, Point, Rectangle, Renderer, Theme, mouse};
use lotus_framework_core::theme::metrics::{CONTROL_RADIUS, GAP, RAIL_TARGET};

use crate::motion::Indicator;

/// Small, stationary status marks for a desktop rail item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RailIndicator {
    /// A clock: displayed data has not been verified in the current session.
    Saved,
    /// An outlined minus: the required data has not arrived.
    Waiting,
    /// An exclamation: the connection or data source needs attention.
    Attention,
}

pub(super) fn view<'a, M: 'a>(
    glyph: Element<'a, M>,
    indicator: Option<RailIndicator>,
) -> Element<'a, M> {
    let Some(indicator) = indicator else {
        return glyph;
    };
    stack![
        container(glyph).center(RAIL_TARGET),
        canvas(indicator).width(RAIL_TARGET).height(RAIL_TARGET),
    ]
    .into()
}

impl<M> canvas::Program<M> for RailIndicator {
    type State = ();

    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let center = Point::new(RAIL_TARGET / 2.0 + 9.0, RAIL_TARGET / 2.0 + 9.0);
        let background = crate::theme::chrome(theme);
        let attention = theme.palette().warning;
        let circle = canvas::Path::circle(center, 5.0);
        frame.fill(&canvas::Path::circle(center, 7.0), background);

        let stroke = canvas::Stroke::default().with_width(1.25);
        match self {
            Self::Saved => {
                frame.fill(&circle, attention);
                let hands = canvas::Path::new(|path| {
                    path.move_to(Point::new(center.x, center.y - 2.5));
                    path.line_to(center);
                    path.line_to(Point::new(center.x + 2.0, center.y));
                });
                frame.stroke(&hands, stroke.with_color(background));
            }
            Self::Waiting => {
                frame.stroke(&circle, stroke.with_color(attention));
                let minus = canvas::Path::line(
                    Point::new(center.x - 2.0, center.y),
                    Point::new(center.x + 2.0, center.y),
                );
                frame.stroke(&minus, stroke.with_color(attention));
            }
            Self::Attention => {
                frame.fill(&circle, attention);
                let line = canvas::Path::line(
                    Point::new(center.x, center.y - 2.5),
                    Point::new(center.x, center.y + 0.5),
                );
                frame.stroke(&line, stroke.with_color(background));
                frame.fill(
                    &canvas::Path::circle(Point::new(center.x, center.y + 2.5), 0.65),
                    background,
                );
            }
        }
        vec![frame.into_geometry()]
    }
}

/// Inside the scrollable so the mark and its target always scroll together.
pub(super) fn track<'a, M: 'a>(
    column: Element<'a, M>,
    selected: Option<usize>,
    ink: Option<iced::Color>,
) -> Element<'a, M> {
    let center = selected
        .and_then(|index| u16::try_from(index).ok())
        .map(|index| RAIL_TARGET / 2.0 + f32::from(index) * (RAIL_TARGET + GAP));
    let track = Indicator {
        target: center,
        paint: move |frame: &mut canvas::Frame, theme: &Theme, size: iced::Size, y: f32| {
            if ink.is_some() {
                let tile = canvas::Path::rounded_rectangle(
                    Point::new((size.width - RAIL_TARGET) / 2.0, y - RAIL_TARGET / 2.0),
                    iced::Size::new(RAIL_TARGET, RAIL_TARGET),
                    CONTROL_RADIUS.into(),
                );
                frame.fill(
                    &tile,
                    iced::Color::WHITE.scale_alpha(super::RAIL_SELECTION_ALPHA),
                );
            }
            let mark = canvas::Path::rounded_rectangle(
                Point::new(2.0, y - 8.0),
                iced::Size::new(3.0, 16.0),
                1.5.into(),
            );
            frame.fill(&mark, ink.unwrap_or(theme.palette().primary));
        },
    };
    stack![column]
        .push_under(canvas(track).width(iced::Fill).height(iced::Fill))
        .into()
}
