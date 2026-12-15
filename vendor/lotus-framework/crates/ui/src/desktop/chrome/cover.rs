//! Clip the content while chrome moves over it, preserving its layout and widget state.

use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Widget, layout, renderer, widget,
};
use iced::time::{Duration, Instant};
use iced::{
    Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse, overlay,
    window,
};

use super::ChromeEvent;

pub(super) fn clip_top<'a, M: 'a>(
    content: Element<'a, M>,
    top: f32,
    frame: Option<Instant>,
    hovered: bool,
    on_event: impl Fn(ChromeEvent) -> M + 'a,
) -> Element<'a, M> {
    Element::new(Cover {
        content,
        top,
        frame,
        hovered,
        on_event: Box::new(on_event),
    })
}

struct Cover<'a, M> {
    content: Element<'a, M>,
    top: f32,
    frame: Option<Instant>,
    hovered: bool,
    on_event: Box<dyn Fn(ChromeEvent) -> M + 'a>,
}

impl<M> Cover<'_, M> {
    fn visible(&self, bounds: Rectangle, viewport: &Rectangle) -> Option<Rectangle> {
        let top = self.top.min(bounds.height);
        Rectangle {
            y: bounds.y + top,
            height: bounds.height - top,
            ..bounds
        }
        .intersection(viewport)
    }

    fn cursor(&self, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Cursor {
        if cursor
            .position_in(bounds)
            .is_some_and(|point| point.y < self.top)
        {
            mouse::Cursor::Unavailable
        } else {
            cursor
        }
    }
}

impl<M> Widget<M, Theme, Renderer> for Cover<'_, M> {
    fn tag(&self) -> widget::tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> widget::tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<widget::Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut widget::Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        match event {
            Event::Window(window::Event::RedrawRequested(at)) => {
                if let Some(previous) = self.frame {
                    // Iced can run the same frame again after applying a message.
                    if *at > previous {
                        shell.publish((self.on_event)(ChromeEvent::Frame(*at)));
                    }
                    shell.request_redraw_at(previous.max(*at) + Duration::from_millis(16));
                }
            }
            Event::Window(window::Event::Unfocused) if self.hovered => {
                shell.publish((self.on_event)(ChromeEvent::Hover(false)));
            }
            _ => {}
        }
        let Some(visible) = self.visible(layout.bounds(), viewport) else {
            return;
        };
        let cursor = self.cursor(layout.bounds(), cursor);
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, &visible,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let Some(visible) = self.visible(layout.bounds(), viewport) else {
            return mouse::Interaction::None;
        };
        self.content.as_widget().mouse_interaction(
            tree,
            layout,
            self.cursor(layout.bounds(), cursor),
            &visible,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let Some(visible) = self.visible(layout.bounds(), viewport) else {
            return;
        };
        renderer.with_layer(visible, |renderer| {
            self.content.as_widget().draw(
                tree,
                renderer,
                theme,
                style,
                layout,
                self.cursor(layout.bounds(), cursor),
                &visible,
            );
        });
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut widget::Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'a, M, Theme, Renderer>> {
        let visible = self.visible(layout.bounds(), viewport)?;
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, &visible, translation)
    }
}
