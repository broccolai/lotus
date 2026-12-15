//! Fixed-size artwork for a selection that changes in place.
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer, widget};
use iced::time::{Duration, Instant};
use iced::widget::image::{self, Handle};
use iced::{ContentFit, Element, Event, Length, Rectangle, Renderer, Size, Theme, mouse};
use lotus_framework_core::theme::metrics::CONTROL_RADIUS;

const BLEND: Duration = Duration::from_millis(280);

/// Dissolve between ready images without rescaling the artwork or its surroundings.
pub fn changing_artwork<'a, M: 'a>(image: Option<Handle>, side: f32) -> Element<'a, M> {
    Element::new(Artwork { image, side })
}

struct Artwork {
    image: Option<Handle>,
    side: f32,
}

struct State {
    current: Option<Handle>,
    outgoing: Option<(Handle, Instant)>,
}

impl<M> Widget<M, Theme, Renderer> for Artwork {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State {
            current: self.image.clone(),
            outgoing: None,
        })
    }

    fn diff(&self, tree: &mut widget::Tree) {
        let state = tree.state.downcast_mut::<State>();
        if state.current.as_ref().map(Handle::id) == self.image.as_ref().map(Handle::id) {
            return;
        }
        let previous = std::mem::replace(&mut state.current, self.image.clone());
        // A fast second selection should never promote a barely visible image
        // to full opacity. Keep the dominant layer and bound history to one handle.
        let outgoing = match state.outgoing.take() {
            Some((old, start)) if previous.is_none() || start.elapsed() < BLEND / 2 => {
                Some(old)
            }
            _ => previous,
        };
        state.outgoing = outgoing
            .filter(|old| Some(old.id()) != self.image.as_ref().map(Handle::id))
            .map(|old| (old, Instant::now()));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.side), Length::Fixed(self.side))
    }

    fn layout(
        &mut self,
        _: &mut widget::Tree,
        _: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(self.side, self.side, Size::ZERO))
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        _: &Event,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        if let Some((_, start)) = &state.outgoing {
            if start.elapsed() < BLEND {
                shell.request_redraw();
            } else {
                state.outgoing = None;
            }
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
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let mut paint = |handle: &Handle, opacity| {
            image::draw(
                renderer,
                layout,
                handle,
                None,
                CONTROL_RADIUS.into(),
                ContentFit::Contain,
                image::FilterMethod::default(),
                iced::Rotation::default(),
                opacity,
                1.0,
            );
        };
        let mut mix = 1.0;
        if let Some((old, start)) = &state.outgoing {
            let t = start.elapsed().div_duration_f32(BLEND).min(1.0);
            mix = t * t * (3.0 - 2.0 * t);
            paint(old, 1.0 - mix * mix);
        }
        if let Some(current) = &state.current {
            paint(current, mix);
        }
    }
}
