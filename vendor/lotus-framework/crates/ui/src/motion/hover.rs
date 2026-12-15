//! A passive highlight. Each row paints just its slice of the transition,
//! so keyed lists need no shared cursor registry or per-frame layout scan.

use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Widget, layout, renderer, widget,
};
use iced::{
    Border, Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, mouse, window,
};

use super::Slide;

pub(crate) fn row_hover<'a, M: 'a>(
    content: Element<'a, M>,
    enabled: bool,
    radius: f32,
    opacity: f32,
) -> Element<'a, M> {
    let wash: Element<'a, M> = Element::new(Wash {
        enabled,
        radius,
        opacity,
    });
    iced::widget::stack![content, wash].into()
}

struct Wash {
    enabled: bool,
    radius: f32,
    opacity: f32,
}

#[derive(Default)]
struct State {
    amount: Slide,
    previous: Option<f32>,
    edge: f32,
    hovered: bool,
}

impl<M> Widget<M, Theme, Renderer> for Wash {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _: &mut widget::Tree,
        _: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        if !self.enabled || !bounds.intersects(viewport) {
            *state = State::default();
            return;
        }
        let hovered = cursor.is_over(bounds) && cursor.is_over(*viewport);
        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            if hovered != state.hovered {
                shell.request_redraw();
            }
            return;
        };
        // Only slide across a nearby vertical boundary. Arriving from the
        // side, a popup or a distant row just fades the wash in place.
        let y = cursor
            .position_over(*viewport)
            .filter(|p| p.x >= bounds.x && p.x < bounds.x + bounds.width)
            .map(|p| p.y - bounds.y);
        if hovered != state.hovered {
            let outside = if hovered {
                state.previous
            } else {
                y
            };
            state.edge = match outside {
                Some(v) if v < 0.0 && v >= -bounds.height => -1.0,
                Some(v) if v >= bounds.height && v < 2.0 * bounds.height => 1.0,
                _ => 0.0,
            };
            state.hovered = hovered;
        }
        state.previous = y;
        if state.amount.advance(*now, f32::from(hovered)) {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let amount = state.amount.position(0.0);
        if !self.enabled || amount <= 0.0 {
            return;
        }
        let mut bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        bounds.y += state.edge * (1.0 - amount) * bounds.height;
        let alpha = if state.edge == 0.0 {
            amount
        } else {
            1.0
        };
        renderer.with_layer(clip, |renderer| {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: Border::default().rounded(self.radius),
                    ..renderer::Quad::default()
                },
                Color::WHITE.scale_alpha(self.opacity * alpha),
            );
        });
    }
}
