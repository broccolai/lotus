//! Measure trailing controls first. If they crowd the input, give the input
//! its own line. Both layouts retain the same widget tree and keyboard order.
use iced::advanced::{
    Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer, widget,
};
use iced::widget::row;
use iced::{Center, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};
use lotus_framework_core::theme::metrics::{CONTROL, GAP};

const MIN_SEARCH: f32 = 120.0;

pub(super) fn compose<'a, M: 'a>(
    field: Element<'a, M>,
    utilities: Vec<Element<'a, M>>,
) -> Element<'a, M> {
    if utilities.is_empty() {
        return field;
    }
    let tools = row(utilities).spacing(GAP).align_y(Center).wrap();
    Element::new(SearchLine([field, tools.into()]))
}

struct SearchLine<'a, M>([Element<'a, M>; 2]);

impl<M> Widget<M, Theme, Renderer> for SearchLine<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn children(&self) -> Vec<widget::Tree> {
        self.0.iter().map(widget::Tree::new).collect()
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(&self.0);
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = limits.max().width;
        let tools = self.0[1].as_widget_mut().layout(
            &mut tree.children[1],
            renderer,
            &limits.loose(),
        );
        let remaining = width - tools.size().width - GAP;
        let stacked = remaining < MIN_SEARCH || tools.size().height > CONTROL;
        let field_width = if stacked {
            width
        } else {
            remaining
        };
        let field = self.0[0].as_widget_mut().layout(
            &mut tree.children[0],
            renderer,
            &layout::Limits::new(Size::ZERO, Size::new(field_width, CONTROL)),
        );
        let (offset, height) = if stacked {
            let y = field.size().height + GAP;
            ((0.0, y), y + tools.size().height)
        } else {
            (
                (field_width + GAP, (CONTROL - tools.size().height) / 2.0),
                CONTROL,
            )
        };
        layout::Node::with_children(
            Size::new(width, height),
            vec![field, tools.move_to(offset)],
        )
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |op| {
            for ((child, state), slot) in self
                .0
                .iter_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
            {
                child.as_widget_mut().operate(state, slot, renderer, op);
            }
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
        for ((child, state), slot) in self
            .0
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child.as_widget_mut().update(
                state, event, slot, cursor, renderer, clipboard, shell, viewport,
            );
        }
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
        for ((child, state), slot) in
            self.0.iter().zip(&tree.children).zip(layout.children())
        {
            child
                .as_widget()
                .draw(state, renderer, theme, style, slot, cursor, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.0
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((child, state), slot)| {
                child
                    .as_widget()
                    .mouse_interaction(state, slot, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        overlay::from_children(&mut self.0, tree, layout, renderer, viewport, translation)
    }
}
