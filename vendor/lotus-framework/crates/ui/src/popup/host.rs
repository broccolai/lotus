use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, overlay, renderer, widget};
use iced::keyboard::key::Named;
use iced::{
    Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector,
    keyboard, mouse, touch,
};
use lotus_framework_core::theme::metrics::{GAP, UNIT};

use super::motion::PanelMotion;
use super::operation::{self, Focus};
use super::{
    Dismiss, Dismissed, HostOptions, Panel, PanelId, Placement, Position, RegionActions,
};
use crate::surfaces::{Side, anchored_bounds, rail_popover_bounds};

pub(super) struct Host<'a, M> {
    pub(super) body: Element<'a, M>,
    pub(super) panel: Option<Panel<'a, M>>,
    pub(super) options: HostOptions<'a>,
    pub(super) on_dismiss: Box<dyn Fn(Dismissed) -> M + 'a>,
}

#[derive(Default)]
struct State {
    key: Option<Key>,
    motion: PanelMotion,
    restore: Option<&'static str>,
    focus_panel: bool,
    keyboard_activation: bool,
    dismissed: Option<Dismiss>,
    suppressed_release: Option<Press>,
    geometry: operation::Geometry,
    reported: Option<Placement>,
    target_press: Option<(Press, usize)>,
    body_press: Option<Press>,
    panel_press: Option<Press>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    id: PanelId,
    position: Position,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    Mouse(mouse::Button),
    Touch(touch::Finger),
}

impl Press {
    fn started(event: &Event, cursor: mouse::Cursor) -> Option<(Self, Point)> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(button)) => cursor
                .position()
                .map(|position| (Self::Mouse(*button), position)),
            Event::Touch(touch::Event::FingerPressed { id, position }) => {
                Some((Self::Touch(*id), *position))
            }
            _ => None,
        }
    }

    fn ended(event: &Event) -> Option<Self> {
        match event {
            Event::Mouse(mouse::Event::ButtonReleased(button)) => {
                Some(Self::Mouse(*button))
            }
            Event::Touch(
                touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. },
            ) => Some(Self::Touch(*id)),
            _ => None,
        }
    }
}

fn pointer_position(event: &Event, cursor: mouse::Cursor) -> Option<Point> {
    match event {
        Event::Touch(
            touch::Event::FingerPressed { position, .. }
            | touch::Event::FingerMoved { position, .. }
            | touch::Event::FingerLifted { position, .. },
        ) => Some(*position),
        Event::Mouse(_) => cursor.position(),
        _ => None,
    }
}

fn chrome(options: HostOptions<'_>, size: Size) -> Option<Rectangle> {
    options
        .frameless
        .then(|| crate::desktop::window_actions_bounds(size))
}

fn avoid_chrome(mut bounds: Rectangle, viewport: Size, chrome: Rectangle) -> Rectangle {
    if bounds.intersects(&chrome) {
        let left = chrome.x - UNIT - bounds.width;
        if left >= GAP {
            bounds.x = bounds.x.min(left);
        } else {
            bounds.y = bounds.y.max(chrome.y + chrome.height + UNIT);
            bounds.height = bounds
                .height
                .min((viewport.height - GAP - bounds.y).max(0.0));
        }
    }
    bounds
}

impl<M> Host<'_, M> {
    fn key(&self) -> Option<Key> {
        self.panel.as_ref().map(|panel| Key {
            id: panel.id(),
            position: panel.position,
        })
    }

    fn layout_panel(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        body: &layout::Node,
    ) -> layout::Node {
        let viewport = Rectangle::with_size(body.size());
        let panel = self.panel.as_mut().expect("panel layout requires a panel");
        let state = tree.state.downcast_mut::<State>();
        let [body_tree, panel_tree] = tree.children.as_mut_slice() else {
            unreachable!("open host has a panel tree")
        };
        let max_size = Size::new(
            panel
                .width
                .dips()
                .min((viewport.width - 2.0 * GAP).max(0.0)),
            (viewport.height - 2.0 * GAP).max(0.0),
        );
        let limits = layout::Limits::new(Size::ZERO, max_size);
        let panel_node = panel
            .body
            .as_widget_mut()
            .layout(panel_tree, renderer, &limits);
        let desired = panel_node.size();
        let id = widget::Id::new(panel.id().anchor().name());
        let switchers = (self.options.frameless && panel.position != Position::Centered)
            .then(|| {
                self.options
                    .switchers
                    .iter()
                    .map(|id| widget::Id::new(id))
                    .collect::<Vec<_>>()
            });
        state.geometry = operation::geometry(
            &mut self.body,
            body_tree,
            Layout::new(body),
            renderer,
            operation::Measure {
                anchor: &id,
                viewport,
                switchers: switchers.as_deref(),
                track_region: panel.region.is_some(),
            },
        );
        let mut bounds = match panel.position {
            position @ (Position::Anchored(_) | Position::Rail) => {
                let Some(anchor) = state.geometry.anchor else {
                    return layout::Node::new(Size::ZERO);
                };
                match position {
                    Position::Anchored(alignment) => {
                        anchored_bounds(anchor, viewport, desired, alignment, Side::Below)
                    }
                    Position::Rail => rail_popover_bounds(anchor, viewport, desired),
                    Position::Centered => unreachable!("position has an anchor"),
                }
            }
            Position::Centered => Rectangle {
                x: (viewport.width - desired.width) / 2.0,
                y: (viewport.height - desired.height) / 2.0,
                width: desired.width,
                height: desired.height,
            },
        };
        if let Some(chrome) = chrome(self.options, viewport.size()) {
            bounds = avoid_chrome(bounds, viewport.size(), chrome);
        }
        let node = panel
            .body
            .as_widget_mut()
            .layout(
                panel_tree,
                renderer,
                &layout::Limits::new(Size::ZERO, bounds.size()),
            )
            .move_to(Point::new(bounds.x, bounds.y));
        if state.focus_panel && bounds.width > 0.0 && bounds.height > 0.0 {
            operation::focus(
                &mut self.body,
                body_tree,
                Layout::new(body),
                renderer,
                Focus::Clear,
            );
            // Rail utilities opened by pointer start at rest. Tab and Shift+Tab
            // can then enter the new panel from either end.
            if panel.position != Position::Rail || state.keyboard_activation {
                operation::focus(
                    &mut panel.body,
                    panel_tree,
                    Layout::new(&node),
                    renderer,
                    Focus::First,
                );
            }
            state.focus_panel = false;
        }
        node
    }
}

impl State {
    fn swallow_release<M>(&mut self, event: &Event, shell: &mut Shell<'_, M>) -> bool {
        if Press::ended(event).is_some_and(|press| self.suppressed_release == Some(press)) {
            self.suppressed_release = None;
            shell.capture_event();
            return true;
        }
        false
    }

    fn clear_pointer(&mut self) {
        self.suppressed_release = None;
        self.target_press = None;
        self.body_press = None;
        self.panel_press = None;
    }

    fn body_control(&self, options: HostOptions<'_>, size: Size, point: Point) -> bool {
        self.geometry.switcher_at(point)
            || chrome(options, size).is_some_and(|bounds| bounds.contains(point))
    }

    fn body_cursor(
        &self,
        options: HostOptions<'_>,
        size: Size,
        cursor: mouse::Cursor,
    ) -> mouse::Cursor {
        if cursor
            .position()
            .is_some_and(|point| self.body_control(options, size, point))
        {
            cursor
        } else {
            mouse::Cursor::Unavailable
        }
    }

    fn pointer_route(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        point: Option<Point>,
        over_panel: bool,
        over_body: bool,
        track_region: bool,
    ) -> PointerRoute {
        let target = point
            .filter(|_| track_region && !over_panel && !over_body)
            .and_then(|point| self.geometry.target_at(point));
        if let Some(press) = Press::ended(event) {
            if self
                .target_press
                .is_some_and(|(started, _)| started == press)
            {
                let clicked = self.target_press.take().map(|(_, index)| index);
                return match clicked.filter(|_| {
                    !matches!(event, Event::Touch(touch::Event::FingerLost { .. }))
                }) {
                    Some(index) if Some(index) == target => PointerRoute::Target(index),
                    _ => PointerRoute::Consume,
                };
            }
            if self.body_press == Some(press) {
                self.body_press = None;
                return PointerRoute::Body { over_body };
            }
            if self.panel_press == Some(press) {
                self.panel_press = None;
                return PointerRoute::Panel;
            }
        }
        if over_panel {
            if let Some((press, _)) = Press::started(event, cursor) {
                self.panel_press = Some(press);
            }
            return PointerRoute::Panel;
        }
        if self.panel_press.is_some()
            && matches!(
                event,
                Event::Mouse(mouse::Event::CursorMoved { .. })
                    | Event::Touch(touch::Event::FingerMoved { .. })
            )
        {
            return PointerRoute::Panel;
        }
        if over_body {
            if let Some((press, _)) = Press::started(event, cursor) {
                self.body_press = Some(press);
            }
            return PointerRoute::Body { over_body };
        }
        if let Some((press, _)) = Press::started(event, cursor) {
            if let Some(index) = target
                && matches!(press, Press::Mouse(mouse::Button::Left) | Press::Touch(_))
            {
                self.target_press = Some((press, index));
                return PointerRoute::Consume;
            }
            return PointerRoute::Outside(press);
        }
        if matches!(
            event,
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
        ) {
            return PointerRoute::Panel;
        }
        if matches!(event, Event::Mouse(_) | Event::Touch(_)) {
            return PointerRoute::Consume;
        }
        PointerRoute::Panel
    }

    fn report<M>(
        &mut self,
        bounds: Rectangle,
        region: Option<&RegionActions<'_, M>>,
        shell: &mut Shell<'_, M>,
    ) {
        if let Some(region) = region {
            let placement = Placement {
                panel: bounds,
                region: self.geometry.region,
            };
            if self.reported != Some(placement) {
                self.reported = Some(placement);
                shell.publish((region.on_placed)(placement));
            }
        }
    }

    fn begin_panel_input<M>(
        &mut self,
        event: &Event,
        bounds: Rectangle,
        region: Option<&RegionActions<'_, M>>,
        on_dismiss: &dyn Fn(Dismiss) -> M,
        shell: &mut Shell<'_, M>,
    ) -> bool {
        if self.dismissed.is_some() {
            shell.capture_event();
            return false;
        }
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            self.dismiss(Dismiss::AnchorLost, on_dismiss, shell);
            return false;
        }
        self.report(bounds, region, shell);
        if matches!(
            event,
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(Named::Escape),
                ..
            })
        ) {
            self.dismiss(Dismiss::Escape, on_dismiss, shell);
            return false;
        }
        true
    }

    fn deliver<M>(
        &mut self,
        route: PointerRoute,
        region: Option<&RegionActions<'_, M>>,
        on_dismiss: &dyn Fn(Dismiss) -> M,
        shell: &mut Shell<'_, M>,
    ) -> Option<Delivery> {
        match route {
            PointerRoute::Panel => return Some(Delivery::Panel),
            PointerRoute::Body { over_body } => return Some(Delivery::Body { over_body }),
            PointerRoute::Outside(press) => {
                self.suppressed_release = Some(press);
                self.dismiss(Dismiss::Outside, on_dismiss, shell);
            }
            PointerRoute::Target(index) => {
                if let Some(region) = region {
                    shell.publish((region.on_target)(index));
                }
                shell.capture_event();
            }
            PointerRoute::Consume => shell.capture_event(),
        }
        None
    }

    fn dismiss<M>(
        &mut self,
        reason: Dismiss,
        on_dismiss: &dyn Fn(Dismiss) -> M,
        shell: &mut Shell<'_, M>,
    ) {
        if self.dismissed.replace(reason).is_none() {
            if self
                .key
                .is_some_and(|key| key.position != Position::Centered)
                && self.motion.dismiss(reason)
            {
                shell.request_redraw();
            } else {
                shell.publish(on_dismiss(reason));
            }
        }
        shell.capture_event();
    }
}

enum Delivery {
    Panel,
    Body { over_body: bool },
}

#[derive(Clone, Copy)]
enum PointerRoute {
    Panel,
    Body { over_body: bool },
    Target(usize),
    Outside(Press),
    Consume,
}

impl<M: Clone> Widget<M, Theme, Renderer> for Host<'_, M> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State {
            key: self.key(),
            focus_panel: self.panel.is_some(),
            ..State::default()
        })
    }

    fn children(&self) -> Vec<widget::Tree> {
        let mut children = vec![widget::Tree::new(&self.body)];
        if let Some(panel) = &self.panel {
            children.push(widget::Tree::new(&panel.body));
        }
        children
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.children[0].diff(&self.body);
        let state = tree.state.downcast_mut::<State>();
        let next = self.key();
        if state.key == next {
            if let Some(panel) = &self.panel {
                tree.children[1].diff(&panel.body);
            }
            return;
        }
        state.restore = match (state.key, next, state.dismissed) {
            (Some(key), None, None | Some(Dismiss::Outside | Dismiss::Escape))
                if !self.options.application_focus_return =>
            {
                Some(key.id.anchor().name())
            }
            _ => None,
        };
        state.key = next;
        state.motion = PanelMotion::open(next.map(|key| key.position));
        state.dismissed = None;
        state.focus_panel = next.is_some();
        state.target_press = None;
        state.body_press = None;
        state.panel_press = None;
        state.reported = None;
        tree.children.truncate(1);
        if let Some(panel) = &self.panel {
            tree.children.push(widget::Tree::new(&panel.body));
        }
    }

    fn size(&self) -> Size<Length> {
        self.body.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let body =
            self.body
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, limits);
        let size = body.size();
        if self.panel.is_some() {
            let panel = self.layout_panel(tree, renderer, &body);
            return layout::Node::with_children(size, vec![body, panel]);
        }
        if let Some(id) = tree.state.downcast_mut::<State>().restore.take() {
            let id = widget::Id::new(id);
            let body_layout = Layout::new(&body);
            let body_tree = &mut tree.children[0];
            if operation::geometry(
                &mut self.body,
                body_tree,
                body_layout,
                renderer,
                operation::Measure {
                    anchor: &id,
                    viewport: Rectangle::with_size(size),
                    switchers: None,
                    track_region: false,
                },
            )
            .anchor
            .is_some()
            {
                operation::focus(
                    &mut self.body,
                    body_tree,
                    body_layout,
                    renderer,
                    Focus::Anchor(&id),
                );
            }
        }
        layout::Node::with_children(size, vec![body])
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        if let Some(panel) = &mut self.panel {
            panel.body.as_widget_mut().operate(
                &mut tree.children[1],
                panel_layout(layout),
                renderer,
                operation,
            );
        } else {
            self.body.as_widget_mut().operate(
                &mut tree.children[0],
                body_layout(layout),
                renderer,
                operation,
            );
        }
    }

    // Keep focus loss, pointer ownership and event capture in one ordered dispatcher.
    #[allow(clippy::too_many_lines)]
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
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Keyboard(keyboard::Event::KeyPressed { .. }) => {
                state.keyboard_activation = true;
            }
            Event::Mouse(mouse::Event::ButtonPressed(_))
            | Event::Touch(touch::Event::FingerPressed { .. })
            | Event::Window(iced::window::Event::Unfocused) => {
                state.keyboard_activation = false;
            }
            _ => {}
        }
        if let Some(reason) = state.motion.update(event, shell)
            && let Some(key) = state.key
        {
            shell.publish((self.on_dismiss)(Dismissed {
                panel: key.id,
                reason,
            }));
        }
        if state.swallow_release(event, shell) {
            return;
        }
        if matches!(event, Event::Window(iced::window::Event::Unfocused)) {
            state.clear_pointer();
            self.body.as_widget_mut().update(
                &mut tree.children[0],
                event,
                body_layout(layout),
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
            if let Some(panel) = &self.panel {
                let id = panel.id();
                let on_dismiss =
                    |reason| (self.on_dismiss)(Dismissed { panel: id, reason });
                state.dismiss(Dismiss::FocusLost, &on_dismiss, shell);
            }
            return;
        }

        if let Some(panel) = &mut self.panel {
            let id = panel.id();
            let on_dismiss = |reason| (self.on_dismiss)(Dismissed { panel: id, reason });
            if matches!(event, Event::Window(_)) {
                self.body.as_widget_mut().update(
                    &mut tree.children[0],
                    event,
                    body_layout(layout),
                    state.body_cursor(self.options, layout.bounds().size(), cursor),
                    renderer,
                    clipboard,
                    shell,
                    viewport,
                );
            }
            let panel_layout = panel_layout(layout);
            let bounds = panel_layout.bounds();
            if !state.begin_panel_input(
                event,
                bounds,
                panel.region.as_ref(),
                &on_dismiss,
                shell,
            ) {
                return;
            }
            let point = pointer_position(event, cursor);
            let over_panel = point.is_some_and(|point| bounds.contains(point));
            let over_body = point.is_some_and(|point| {
                state.body_control(self.options, layout.bounds().size(), point)
            });
            let route_to = state.pointer_route(
                event,
                cursor,
                point,
                over_panel,
                over_body,
                panel.region.is_some(),
            );
            let Some(delivery) =
                state.deliver(route_to, panel.region.as_ref(), &on_dismiss, shell)
            else {
                return;
            };
            if let Delivery::Body { over_body } = delivery {
                let cursor = if over_body {
                    cursor
                } else {
                    mouse::Cursor::Unavailable
                };
                route(
                    &mut self.body,
                    &mut tree.children[0],
                    event,
                    body_layout(layout),
                    cursor,
                    renderer,
                    clipboard,
                    shell,
                    viewport,
                );
                shell.capture_event();
                return;
            }
            route(
                &mut panel.body,
                &mut tree.children[1],
                event,
                panel_layout,
                if over_panel || Press::ended(event).is_none() {
                    cursor
                } else {
                    mouse::Cursor::Unavailable
                },
                renderer,
                clipboard,
                shell,
                &bounds,
            );
            if matches!(
                event,
                Event::Keyboard(_) | Event::Mouse(_) | Event::Touch(_)
            ) {
                shell.capture_event();
            }
        } else {
            route(
                &mut self.body,
                &mut tree.children[0],
                event,
                body_layout(layout),
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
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
        use renderer::Renderer as _;

        let body_cursor = if self.panel.is_some() {
            tree.state.downcast_ref::<State>().body_cursor(
                self.options,
                layout.bounds().size(),
                cursor,
            )
        } else {
            cursor
        };
        self.body.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            body_layout(layout),
            body_cursor,
            viewport,
        );
        if let Some(panel) = &self.panel {
            let panel_layout = panel_layout(layout);
            let bounds = panel_layout.bounds();
            if bounds.width <= 0.0 || bounds.height <= 0.0 {
                return;
            }
            if panel.position == Position::Centered {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: layout.bounds(),
                        ..renderer::Quad::default()
                    },
                    Color::BLACK.scale_alpha(0.4),
                );
            }
            let state = tree.state.downcast_ref::<State>();
            let offset =
                state
                    .motion
                    .translation(panel.position, state.geometry.anchor, bounds);
            renderer.with_translation(offset, |renderer| {
                renderer.with_layer(bounds, |renderer| {
                    panel.body.as_widget().draw(
                        &tree.children[1],
                        renderer,
                        theme,
                        style,
                        panel_layout,
                        cursor,
                        &bounds,
                    );
                });
            });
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
        if let Some(panel) = &self.panel {
            let panel_layout = panel_layout(layout);
            if cursor.is_over(panel_layout.bounds()) {
                return panel.body.as_widget().mouse_interaction(
                    &tree.children[1],
                    panel_layout,
                    cursor,
                    &panel_layout.bounds(),
                    renderer,
                );
            }
            if !cursor.position().is_some_and(|point| {
                tree.state.downcast_ref::<State>().body_control(
                    self.options,
                    layout.bounds().size(),
                    point,
                )
            }) {
                return mouse::Interaction::None;
            }
        }
        self.body.as_widget().mouse_interaction(
            &tree.children[0],
            body_layout(layout),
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
        if let Some(panel) = &mut self.panel {
            let panel_layout = panel_layout(layout);
            if panel_layout.bounds().width <= 0.0 || panel_layout.bounds().height <= 0.0 {
                return None;
            }
            panel.body.as_widget_mut().overlay(
                &mut tree.children[1],
                panel_layout,
                renderer,
                &panel_layout.bounds(),
                translation,
            )
        } else {
            self.body.as_widget_mut().overlay(
                &mut tree.children[0],
                body_layout(layout),
                renderer,
                viewport,
                translation,
            )
        }
    }
}

fn body_layout(layout: Layout<'_>) -> Layout<'_> {
    layout.children().next().expect("host has a body layout")
}

fn panel_layout(layout: Layout<'_>) -> Layout<'_> {
    layout
        .children()
        .nth(1)
        .expect("open host has a panel layout")
}

#[allow(clippy::too_many_arguments)]
fn route<M>(
    content: &mut Element<'_, M>,
    tree: &mut widget::Tree,
    event: &Event,
    layout: Layout<'_>,
    cursor: mouse::Cursor,
    renderer: &Renderer,
    clipboard: &mut dyn Clipboard,
    shell: &mut Shell<'_, M>,
    viewport: &Rectangle,
) {
    if let Event::Keyboard(keyboard::Event::KeyPressed {
        key: keyboard::Key::Named(Named::Tab),
        modifiers,
        ..
    }) = event
    {
        operation::focus(
            content,
            tree,
            layout,
            renderer,
            Focus::Cycle {
                backwards: modifiers.shift(),
            },
        );
        shell.request_redraw();
        shell.capture_event();
        return;
    }
    if Press::started(event, cursor).is_some() {
        operation::focus(content, tree, layout, renderer, Focus::Clear);
    }
    content.as_widget_mut().update(
        tree, event, layout, cursor, renderer, clipboard, shell, viewport,
    );
}
