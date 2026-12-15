//! Adjacent frame and background materials, each composited once over the backdrop.

use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::renderer::{self, Headless as _, Renderer as _};
use iced::advanced::{Layout, Widget, layout, widget};
use iced::widget::canvas;
use iced::{
    Border, Color, Element, Length, Padding, Point, Rectangle, Renderer, Size, Theme,
    Vector, mouse,
};
use lotus_framework_core::theme::metrics::WORKSPACE_FRAME_INSET;

use crate::theme::{self, WORKSPACE_RADIUS};

pub(super) fn accent<'a, M: 'a>(rail: f32, paint: Color) -> Element<'a, M> {
    Element::new(AccentFrame {
        rail,
        paint,
        sidebar: false,
    })
}

pub(super) fn sidebar<'a, M: 'a>(rail: f32, paint: Color) -> Element<'a, M> {
    Element::new(AccentFrame {
        rail,
        paint,
        sidebar: true,
    })
}

struct AccentFrame {
    rail: f32,
    paint: Color,
    sidebar: bool,
}

impl<M> Widget<M, Theme, Renderer> for AccentFrame {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _: &mut widget::Tree,
        _: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(Length::Fill, Length::Fill, Size::ZERO))
    }

    fn draw(
        &self,
        _: &widget::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        let pane = bounds.shrink(Padding::from(WORKSPACE_FRAME_INSET).left(self.rail));
        let opacity = theme.palette().background.a;
        let mut accent = super::frame_paint(self.paint, opacity);
        // Wide navigation shows more of the backdrop, independently of the
        // content opacity. A solid window must never reveal the desktop.
        if self.sidebar && opacity < 1.0 {
            accent.a = 0.72;
        }
        let (background, shade) = theme::workspace_glass(theme);

        // Tiny Skia paints a stroke over the fill, which would darken the rail.
        if renderer.name() != "wgpu" || pane.width.min(pane.height) < 2.0 * WORKSPACE_RADIUS
        {
            draw_paths(renderer, bounds, pane, accent, background);
        } else {
            // WGPU mixes fill and border in one shader. Extend the outer curve past
            // the window so only the inner curve separates the two materials.
            let width = self.rail + WORKSPACE_RADIUS;
            let quad = renderer::Quad {
                bounds: pane.expand(width),
                border: Border::default()
                    .rounded(width + WORKSPACE_RADIUS)
                    .width(width)
                    .color(accent),
                ..renderer::Quad::default()
            };
            renderer.with_layer(clip, |renderer| renderer.fill_quad(quad, background));
        }

        if let Some(shade) = shade
            && pane.width > 0.0
            && pane.height > 0.0
        {
            let gradient = iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
                .add_stop(0.0, shade.scale_alpha(0.0))
                .add_stop(1.0, shade);
            let quad = renderer::Quad {
                bounds: pane,
                border: Border::default().rounded(WORKSPACE_RADIUS),
                ..renderer::Quad::default()
            };
            renderer.with_layer(clip, |renderer| renderer.fill_quad(quad, gradient));
        }
    }
}

fn draw_paths(
    renderer: &mut Renderer,
    bounds: Rectangle,
    pane: Rectangle,
    accent: Color,
    background: Color,
) {
    let mut frame = canvas::Frame::new(renderer, bounds.size());
    let origin = Point::new(pane.x - bounds.x, pane.y - bounds.y);
    let radius = WORKSPACE_RADIUS.into();
    let has_pane = pane.width > 0.0 && pane.height > 0.0;
    if has_pane {
        frame.fill(
            &canvas::Path::rounded_rectangle(origin, pane.size(), radius),
            background,
        );
    }
    let outline = canvas::Path::new(|path| {
        path.rectangle(Point::ORIGIN, bounds.size());
        if has_pane {
            path.rounded_rectangle(origin, pane.size(), radius);
        }
    });
    frame.fill(
        &outline,
        canvas::Fill {
            style: accent.into(),
            rule: canvas::fill::Rule::EvenOdd,
        },
    );
    renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
        renderer.draw_geometry(frame.into_geometry());
    });
}
