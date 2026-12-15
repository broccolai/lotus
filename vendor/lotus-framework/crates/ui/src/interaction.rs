//! Widget identity and focus restoration for changing views.
use iced::advanced::{
    Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer, widget,
};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};

/// Reset widget state when an entity or transaction changes, even at the same row slot.
pub fn scope<'a, K: Eq + Clone + 'static, M: 'a>(
    identity: K,
    content: Element<'a, M>,
) -> Element<'a, M> {
    Element::new(Region { identity, content })
}

struct Region<'a, K, M> {
    identity: K,
    content: Element<'a, M>,
}
struct ScopeState<K>(K);

impl<K: Eq + Clone + 'static, M> Widget<M, Theme, Renderer> for Region<'_, K, M> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<ScopeState<K>>()
    }
    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(ScopeState(self.identity.clone()))
    }
    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut widget::Tree) {
        let identity = &mut tree.state.downcast_mut::<ScopeState<K>>().0;
        if *identity == self.identity {
            tree.diff_children(std::slice::from_ref(&self.content));
        } else {
            identity.clone_from(&self.identity);
            tree.children[0] = widget::Tree::new(&self.content);
        }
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
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }
    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        operation.traverse(&mut |operation| {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout,
                renderer,
                operation,
            );
        });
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
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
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
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut widget::Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'a, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// Restore the former anchor or the current workspace's fallback.
pub fn restore_focus<M: Send + 'static>(
    target: impl Into<widget::Id>,
    fallback: impl Into<widget::Id>,
) -> iced::Task<M> {
    struct Restore<M> {
        target: widget::Id,
        fallback: widget::Id,
        found: bool,
        marker: std::marker::PhantomData<M>,
    }
    impl<M: Send + 'static> widget::Operation<M> for Restore<M> {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn widget::Operation<M>)) {
            operate(self);
        }
        fn focusable(
            &mut self,
            id: Option<&widget::Id>,
            _: Rectangle,
            _: &mut dyn widget::operation::Focusable,
        ) {
            self.found |= id == Some(&self.target);
        }
        fn finish(&self) -> widget::operation::Outcome<M> {
            widget::operation::Outcome::Chain(Box::new(
                widget::operation::focusable::focus(if self.found {
                    self.target.clone()
                } else {
                    self.fallback.clone()
                }),
            ))
        }
    }
    widget::operate(Restore {
        target: target.into(),
        fallback: fallback.into(),
        found: false,
        marker: std::marker::PhantomData,
    })
}
