use iced::widget::{canvas, container, stack};
use iced::{Element, Point, Rectangle, Renderer, Theme, mouse};
use lotus_framework_core::theme::metrics::CONTROL;

use crate::icons::{GlyphSize, GlyphTone, Icon};

/// Passive bounded progress around a glyph, at the standard toolbar control size.
/// The caller supplies progress and any tooltip; this component owns no clock.
pub fn progress_ring<'a, M: 'a>(progress: f32, icon: Icon) -> Element<'a, M> {
    let progress = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    stack![
        canvas(Ring(progress)).width(CONTROL).height(CONTROL),
        container(icon.glyph_with(GlyphSize::Small, GlyphTone::Muted)).center(CONTROL),
    ]
    .into()
}

struct Ring(f32);

impl<M> canvas::Program<M> for Ring {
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
        let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let radius = bounds.width.min(bounds.height) / 2.0 - 3.0;
        let weight = if bounds.width > CONTROL {
            3.0
        } else {
            1.5
        };
        let stroke = canvas::Stroke::default()
            .with_width(weight)
            .with_line_cap(canvas::LineCap::Round);
        frame.stroke(
            &canvas::Path::circle(center, radius),
            stroke.with_color(theme.palette().text.scale_alpha(0.12)),
        );
        if self.0 > 0.0 {
            let arc = canvas::Path::new(|path| {
                // Fixed sampling keeps the small ring smooth without owning animation.
                for step in 0..=64_u16 {
                    let angle = std::f32::consts::TAU * self.0 * f32::from(step) / 64.0
                        - std::f32::consts::FRAC_PI_2;
                    let point = Point::new(
                        center.x + radius * angle.cos(),
                        center.y + radius * angle.sin(),
                    );
                    if step == 0 {
                        path.move_to(point);
                    } else {
                        path.line_to(point);
                    }
                }
            });
            frame.stroke(&arc, stroke.with_color(theme.palette().primary));
        }
        vec![frame.into_geometry()]
    }
}
