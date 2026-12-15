use iced::advanced::widget::operation::scrollable::{AbsoluteOffset, scroll_to};
use iced::advanced::{
    Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer, widget,
};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};

use super::{Anchor, Change, Geometry, Input, RowId, SlotBounds, State};

/// Observe a vertical scroll area and restore its position after rows move.
pub fn scroll<'a, K, M: 'a>(
    content: impl Into<Element<'a, M>>,
    id: widget::Id,
    state: &State<K>,
    on_input: fn(Input) -> M,
) -> Element<'a, M> {
    scroll_with_height(content, id, state, on_input, Length::Fill)
}

pub(crate) fn scroll_with_height<'a, K, M: 'a>(
    content: impl Into<Element<'a, M>>,
    id: widget::Id,
    state: &State<K>,
    on_input: fn(Input) -> M,
    height: Length,
) -> Element<'a, M> {
    let content = crate::layout::scrollable_area(content)
        .id(id.clone())
        .height(height);
    observed(content.into(), Some(id), state, on_input)
}

/// Observe interaction for a surface that arranges its own rows.
pub fn observe<'a, M: 'a>(
    content: Element<'a, M>,
    state: &State<()>,
    on_input: fn(Input) -> M,
) -> Element<'a, M> {
    observed(content, None, state, on_input)
}

fn observed<'a, K, M: 'a>(
    content: Element<'a, M>,
    scroll_id: Option<widget::Id>,
    state: &State<K>,
    on_input: fn(Input) -> M,
) -> Element<'a, M> {
    Element::new(Region {
        content,
        role: Role::List(Box::new(List {
            scroll_id,
            generation: state.generation,
            epoch: state.epoch,
            anchor: state.anchor,
            on_input,
        })),
    })
}

/// Mark a row for pointer holds on a surface that manages its own ordering.
pub fn watch_row<'a, M: 'a>(content: Element<'a, M>) -> Element<'a, M> {
    tagged_row(content, None)
}

pub(super) fn tagged_row<'a, M: 'a>(
    content: Element<'a, M>,
    id: Option<RowId>,
) -> Element<'a, M> {
    Element::new(Region {
        content,
        role: Role::Row(Slot(id)),
    })
}

#[derive(Clone, Copy)]
struct Slot(Option<RowId>);

enum Role<M> {
    Row(Slot),
    List(Box<List<M>>),
}

struct Region<'a, M> {
    content: Element<'a, M>,
    role: Role<M>,
}

struct List<M> {
    scroll_id: Option<widget::Id>,
    generation: u64,
    epoch: u64,
    anchor: Option<Anchor>,
    on_input: fn(Input) -> M,
}

#[derive(Default)]
struct Observed {
    generation: u64,
    epoch: u64,
    hover: bool,
    pressed: bool,
    focus: bool,
    geometry: Geometry,
}

impl<M> List<M> {
    fn publish(&self, shell: &mut Shell<'_, M>, change: Change) {
        shell.publish((self.on_input)(Input {
            generation: self.generation,
            change,
        }));
    }

    fn restore(
        &self,
        content: &mut Element<'_, M>,
        tree: &mut widget::Tree,
        node: &layout::Node,
        renderer: &Renderer,
    ) {
        let Some(id) = &self.scroll_id else {
            return;
        };
        let layout = Layout::new(node);
        let mut offset = 0.0;
        if let Some(anchor) = self.anchor {
            let mut scan = Scan::new(Some(id), layout.bounds(), None);
            content
                .as_widget_mut()
                .operate(tree, layout, renderer, &mut scan);
            if let Some(row) = scan.geometry.rows.iter().find(|row| row.id == anchor.id) {
                offset = (row.top - anchor.offset).max(0.0);
            }
        }
        content.as_widget_mut().operate(
            tree,
            layout,
            renderer,
            &mut scroll_to::<()>(
                id.clone(),
                AbsoluteOffset {
                    x: None,
                    y: Some(offset),
                },
            ),
        );
    }

    fn update(
        &self,
        observed: &mut Observed,
        event: &Event,
        point_in_view: bool,
        scan: Scan<'_>,
        shell: &mut Shell<'_, M>,
    ) {
        if scan.hover != observed.hover {
            observed.hover = scan.hover;
            self.publish(shell, Change::Hover(scan.hover));
        }
        if scan.focus != observed.focus {
            observed.focus = scan.focus;
            self.publish(shell, Change::Focus(scan.focus));
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_))
            | Event::Touch(iced::touch::Event::FingerPressed { .. })
                if point_in_view =>
            {
                observed.pressed = true;
                self.publish(shell, Change::Press(true));
            }
            Event::Mouse(mouse::Event::ButtonReleased(_))
            | Event::Touch(
                iced::touch::Event::FingerLifted { .. }
                | iced::touch::Event::FingerLost { .. },
            ) if observed.pressed => {
                observed.pressed = false;
                self.publish(shell, Change::Press(false));
            }
            Event::Mouse(mouse::Event::WheelScrolled { .. })
            | Event::Touch(iced::touch::Event::FingerMoved { .. })
                if point_in_view =>
            {
                self.publish(shell, Change::Scroll);
            }
            _ => {}
        }

        if scan.geometry != observed.geometry {
            observed.geometry.clone_from(&scan.geometry);
            self.publish(
                shell,
                Change::Geometry {
                    epoch: self.epoch,
                    geometry: scan.geometry,
                },
            );
        }
    }
}

impl<M> Widget<M, Theme, Renderer> for Region<'_, M> {
    fn tag(&self) -> widget::tree::Tag {
        match self.role {
            Role::Row(_) => widget::tree::Tag::of::<Slot>(),
            Role::List(_) => widget::tree::Tag::of::<Observed>(),
        }
    }

    fn state(&self) -> widget::tree::State {
        match &self.role {
            Role::Row(_) => widget::tree::State::None,
            Role::List(list) => widget::tree::State::new(Observed {
                generation: list.generation,
                ..Observed::default()
            }),
        }
    }

    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        if let Role::List(list) = &self.role {
            let observed = tree.state.downcast_mut::<Observed>();
            if observed.generation != list.generation {
                *observed = Observed {
                    generation: list.generation,
                    ..Observed::default()
                };
                tree.children[0] = widget::Tree::new(&self.content);
                return;
            }
        }
        tree.children[0].diff(&self.content);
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
        let child = &mut tree.children[0];
        let node = self.content.as_widget_mut().layout(child, renderer, limits);
        if let Role::List(list) = &self.role {
            let observed = tree.state.downcast_mut::<Observed>();
            if observed.epoch != list.epoch {
                observed.epoch = list.epoch;
                observed.geometry = Geometry::default();
                list.restore(&mut self.content, child, &node, renderer);
            }
        }
        node
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        if let Role::Row(mut slot) = self.role {
            operation.custom(None, layout.bounds(), &mut slot);
        }
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            layout,
            renderer,
            operation,
        );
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
        let child = &mut tree.children[0];
        self.content.as_widget_mut().update(
            child, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        let Role::List(list) = &self.role else {
            return;
        };
        let observed = tree.state.downcast_mut::<Observed>();
        if matches!(event, Event::Window(iced::window::Event::Unfocused)) {
            observed.hover = false;
            observed.pressed = false;
            observed.focus = false;
            list.publish(shell, Change::Reset);
            return;
        }
        let viewport = viewport.intersection(&layout.bounds()).unwrap_or_default();
        let point = match event {
            Event::Touch(
                iced::touch::Event::FingerPressed { position, .. }
                | iced::touch::Event::FingerMoved { position, .. },
            ) => Some(*position),
            _ => cursor.position(),
        };
        let mut scan = Scan::new(list.scroll_id.as_ref(), viewport, point);
        self.content
            .as_widget_mut()
            .operate(child, layout, renderer, &mut scan);
        list.update(
            observed,
            event,
            point.is_some_and(|point| viewport.contains(point)),
            scan,
            shell,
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

struct ScrollArea {
    bounds: Rectangle,
    offset: Vector,
    origin: Option<f32>,
}

struct Scan<'a> {
    target: Option<&'a widget::Id>,
    point: Option<iced::Point>,
    clip: Rectangle,
    translation: Vector,
    pending: Option<ScrollArea>,
    origin: Option<f32>,
    hover: bool,
    focus: bool,
    geometry: Geometry,
}

impl<'a> Scan<'a> {
    fn new(
        target: Option<&'a widget::Id>,
        clip: Rectangle,
        point: Option<iced::Point>,
    ) -> Self {
        Self {
            target,
            point,
            clip,
            translation: Vector::ZERO,
            pending: None,
            origin: None,
            hover: false,
            focus: false,
            geometry: Geometry::default(),
        }
    }
}

impl widget::Operation for Scan<'_> {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        let previous = (self.clip, self.translation, self.origin);
        if let Some(area) = self.pending.take() {
            self.clip = self.clip.intersection(&area.bounds).unwrap_or_default();
            self.translation += area.offset;
            if let Some(origin) = area.origin {
                self.origin = Some(origin);
                self.geometry.offset = area.offset.y;
            }
        }
        visit(self);
        (self.clip, self.translation, self.origin) = previous;
    }

    fn scrollable(
        &mut self,
        id: Option<&widget::Id>,
        bounds: Rectangle,
        content: Rectangle,
        offset: Vector,
        _: &mut dyn widget::operation::Scrollable,
    ) {
        self.pending = Some(ScrollArea {
            bounds: bounds - self.translation,
            offset,
            origin: self
                .target
                .filter(|target| Some(*target) == id)
                .map(|_| content.y - self.translation.y),
        });
    }

    fn focusable(
        &mut self,
        _: Option<&widget::Id>,
        _: Rectangle,
        state: &mut dyn widget::operation::Focusable,
    ) {
        self.focus |= state.is_focused();
    }

    fn custom(
        &mut self,
        _: Option<&widget::Id>,
        bounds: Rectangle,
        state: &mut dyn std::any::Any,
    ) {
        let Some(slot) = state.downcast_ref::<Slot>() else {
            return;
        };
        let bounds = bounds - self.translation;
        self.hover |= self
            .point
            .is_some_and(|point| self.clip.contains(point) && bounds.contains(point));
        if let (Some(id), Some(origin)) = (slot.0, self.origin) {
            self.geometry.rows.push(SlotBounds {
                id,
                top: bounds.y - origin + self.geometry.offset,
                height: bounds.height,
            });
        }
    }
}
