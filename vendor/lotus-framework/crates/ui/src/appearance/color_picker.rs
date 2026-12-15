use iced::widget::canvas;
use iced::widget::canvas::gradient;
use iced::{Color, Element, Fill, Point, Rectangle, Renderer, Theme, mouse};
use lotus_framework_core::theme::metrics::CONTROL_RADIUS;

use crate::fields;
use crate::theme::{self, Rgb};

const MARKER_RADIUS: f32 = 5.0;
const PLANE_HEIGHT: f32 = 116.0;

/// A selection in the visual color editor, before applying contrast rules.
#[derive(Clone, Copy, Debug)]
pub struct ColorPosition {
    pub(super) hue: f32,
    saturation: f32,
    value: f32,
}

impl ColorPosition {
    pub(super) fn from_rgb(Rgb(red, green, blue): Rgb, previous_hue: f32) -> Self {
        let max = red.max(green).max(blue);
        let min = red.min(green).min(blue);
        let range = f32::from(max - min);
        let value = f32::from(max) / 255.0;
        if max == min {
            return Self {
                hue: previous_hue,
                saturation: 0.0,
                value,
            };
        }

        let [r, g, b] = [red, green, blue].map(f32::from);
        let sector = if max == red {
            (g - b) / range
        } else if max == green {
            (b - r) / range + 2.0
        } else {
            (r - g) / range + 4.0
        };
        Self {
            hue: sector.rem_euclid(6.0) * 60.0,
            saturation: range / f32::from(max),
            value,
        }
    }

    pub(super) fn rgb(self) -> Rgb {
        let sector = self.hue / 60.0;
        let channel = |offset: f32| {
            let phase = (offset + sector) % 6.0_f32;
            let mix = phase.min(4.0 - phase).clamp(0.0, 1.0);
            let value = self.value * (1.0 - self.saturation * mix);

            // Saturation, value, and mix are in 0..=1.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let byte = (value * 255.0).round() as u8;
            byte
        };
        Rgb(channel(5.0), channel(3.0), channel(1.0))
    }
}

pub(super) fn hue(position: ColorPosition) -> Element<'static, ColorPosition> {
    fields::range(
        0.0..=360.0,
        position.hue,
        1.0,
        Some(move |hue| ColorPosition { hue, ..position }),
    )
}

pub(super) fn plane(position: ColorPosition) -> Element<'static, ColorPosition> {
    canvas::Canvas::new(Plane(position))
        .width(Fill)
        .height(PLANE_HEIGHT)
        .into()
}

struct Plane(ColorPosition);

impl canvas::Program<ColorPosition> for Plane {
    type State = bool;

    fn update(
        &self,
        dragging: &mut bool,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<ColorPosition>> {
        let point = match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let point = cursor.position_in(bounds)?;
                *dragging = true;
                point
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) if *dragging => {
                cursor.position_from(bounds.position())?
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if std::mem::take(dragging) =>
            {
                return Some(canvas::Action::capture());
            }
            canvas::Event::Window(iced::window::Event::Unfocused) => {
                *dragging = false;
                return None;
            }
            _ => return None,
        };
        let inner = plane_bounds(bounds);
        let position = ColorPosition {
            saturation: ((point.x - inner.x) / inner.width).clamp(0.0, 1.0),
            value: 1.0 - ((point.y - inner.y) / inner.height).clamp(0.0, 1.0),
            ..self.0
        };
        Some(canvas::Action::publish(position).and_capture())
    }

    fn draw(
        &self,
        _dragging: &bool,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let inner = plane_bounds(bounds);
        let start = inner.position();
        let chroma = ColorPosition {
            saturation: 1.0,
            value: 1.0,
            ..self.0
        };
        let horizontal =
            gradient::Linear::new(start, Point::new(start.x + inner.width, start.y))
                .add_stop(0.0, Color::WHITE)
                .add_stop(1.0, theme::color(chroma.rgb()));
        let vertical =
            gradient::Linear::new(start, Point::new(start.x, start.y + inner.height))
                .add_stop(0.0, Color::TRANSPARENT)
                .add_stop(1.0, Color::BLACK);
        let field = canvas::Path::rounded_rectangle(
            Point::ORIGIN,
            bounds.size(),
            CONTROL_RADIUS.into(),
        );
        frame.fill(&field, horizontal);
        frame.fill(&field, vertical);

        let center = Point::new(
            start.x + self.0.saturation * inner.width,
            start.y + (1.0 - self.0.value) * inner.height,
        );
        let marker = canvas::Path::circle(center, MARKER_RADIUS - 1.0);
        frame.stroke(
            &marker,
            canvas::Stroke::default()
                .with_color(Color::BLACK)
                .with_width(3.0),
        );
        frame.stroke(
            &marker,
            canvas::Stroke::default()
                .with_color(Color::WHITE)
                .with_width(1.5),
        );
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        dragging: &bool,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if *dragging || cursor.is_over(bounds) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }
}

fn plane_bounds(bounds: Rectangle) -> Rectangle {
    let inset = MARKER_RADIUS + 1.0;
    Rectangle {
        x: inset,
        y: inset,
        width: (bounds.width - 2.0 * inset).max(1.0),
        height: (bounds.height - 2.0 * inset).max(1.0),
    }
}
