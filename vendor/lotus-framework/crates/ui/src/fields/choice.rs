use std::cell::Cell;

use iced::advanced::widget::operation::{Focusable, Scrollable};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, overlay, renderer, widget};
use iced::keyboard::key::Named;
use iced::widget::operation::AbsoluteOffset;
use iced::widget::{button, column, container, mouse_area, scrollable};
use iced::{
    Element, Event, Fill, Length, Rectangle, Renderer, Size, Theme, Vector, keyboard,
    mouse, touch,
};
use lotus_framework_core::theme::metrics::{COMPACT_CONTROL, GAP};

use crate::controls::{self, ButtonStyle, PickerWidth};
use crate::surfaces::{self, Alignment, Side};
use crate::theme::TextRole;
use crate::typography;

/// A compact settings dropdown. In an open menu arrows highlight an option,
/// Enter or Space selects it, and Escape dismisses it without changing the value.
pub fn choice<'a, T: ToString + PartialEq + Clone + 'a, M: Clone + 'a>(
    options: &'a [T],
    selected: Option<T>,
    on_select: impl Fn(T) -> M + 'a,
) -> Element<'a, M> {
    let index = options
        .iter()
        .position(|option| Some(option) == selected.as_ref());
    let label = selected.map_or_else(String::new, |option| option.to_string());
    if options.is_empty() {
        return controls::picker_button(label, false, PickerWidth::Setting).into();
    }
    Element::new(Choice {
        trigger: controls::picker_button(label, false, PickerWidth::Setting)
            .on_press(())
            .into(),
        options,
        selected: index,
        on_select: Box::new(on_select),
    })
}

struct Choice<'a, T, M> {
    trigger: Element<'a, ()>,
    options: &'a [T],
    selected: Option<usize>,
    on_select: Box<dyn Fn(T) -> M + 'a>,
}

struct State {
    focused: bool,
    active: Cell<Option<usize>>,
    reveal: bool,
    menu: widget::Tree,
}

impl Default for State {
    fn default() -> Self {
        Self {
            focused: false,
            active: Cell::new(None),
            reveal: false,
            menu: widget::Tree::empty(),
        }
    }
}

impl State {
    fn open(&mut self, selected: Option<usize>) {
        self.active.set(Some(selected.unwrap_or(0)));
        self.reveal = true;
        self.menu = widget::Tree::empty();
    }
}

impl Focusable for State {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
        self.active.set(None);
    }
}

impl<T: ToString + Clone, M: Clone> Widget<M, Theme, Renderer> for Choice<'_, T, M> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::default())
    }

    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.trigger)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.trigger));
        let state = tree.state.downcast_mut::<State>();
        state.active.set(
            state
                .active
                .get()
                .map(|index| index.min(self.options.len() - 1)),
        );
    }

    fn size(&self) -> Size<Length> {
        self.trigger.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.trigger
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        _: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        operation.focusable(None, layout.bounds(), tree.state.downcast_mut::<State>());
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
        let state = tree.state.downcast_mut::<State>();
        if matches!(event, Event::Window(iced::window::Event::Unfocused)) {
            state.unfocus();
            tree.children[0] = widget::Tree::new(&self.trigger);
            shell.request_redraw();
            return;
        }
        if let Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(key),
            repeat,
            ..
        }) = event
            && state.focused
        {
            match key {
                Named::Enter | Named::Space if !repeat => {
                    state.open(self.selected);
                    shell.capture_event();
                    shell.request_redraw();
                }
                Named::ArrowDown
                | Named::ArrowRight
                | Named::ArrowUp
                | Named::ArrowLeft => {
                    let next = if matches!(key, Named::ArrowDown | Named::ArrowRight) {
                        self.selected
                            .map_or(0, |index| (index + 1).min(self.options.len() - 1))
                    } else {
                        self.selected
                            .map_or(self.options.len() - 1, |index| index.saturating_sub(1))
                    };
                    shell.publish((self.on_select)(self.options[next].clone()));
                    shell.capture_event();
                }
                _ => {}
            }
            if shell.is_event_captured() {
                return;
            }
        }
        let mut clicked = Vec::new();
        let mut trigger_shell = Shell::new(&mut clicked);
        self.trigger.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            &mut trigger_shell,
            viewport,
        );
        shell.request_redraw_at(trigger_shell.redraw_request());
        if trigger_shell.is_event_captured() {
            shell.capture_event();
        }
        if !clicked.is_empty() {
            state.open(self.selected);
            shell.request_redraw();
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
        self.trigger.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        let state = tree.state.downcast_ref::<State>();
        if state.focused || state.active.get().is_some() {
            crate::focus::draw_outline(renderer, theme, layout.bounds());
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
        self.trigger.as_widget().mouse_interaction(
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
        _: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'a, M, Theme, Renderer>> {
        let state = tree.state.downcast_mut::<State>();
        state.active.get()?;
        let anchor = layout.bounds() + translation;
        if !anchor.intersects(viewport) {
            state.active.set(None);
            return None;
        }
        Some(overlay::Element::new(Box::new(Menu {
            anchor,
            height: menu_height(self.options.len()),
            active: &state.active,
            reveal_on_open: &mut state.reveal,
            tree: &mut state.menu,
            content: menu_content(self.options, self.selected, &state.active),
            options: self.options,
            on_select: self.on_select.as_ref(),
        })))
    }
}

fn menu_height(count: usize) -> f32 {
    row_top(count) + surfaces::MENU_INSET * 2.0
}

#[allow(clippy::cast_precision_loss)]
fn row_top(index: usize) -> f32 {
    // A menu cannot display enough rows for the conversion to lose layout precision.
    (index as f32) * COMPACT_CONTROL
}

fn menu_content<'a, T: ToString>(
    options: &[T],
    selected: Option<usize>,
    active: &'a Cell<Option<usize>>,
) -> Element<'a, MenuEvent> {
    let options = options.iter().enumerate().map(|(index, option)| {
        let label = typography::compact_label(
            option.to_string(),
            TextRole::Body.metrics().0,
            COMPACT_CONTROL,
            iced::alignment::Horizontal::Left,
        );
        let row = button(label)
            .width(Fill)
            .height(COMPACT_CONTROL)
            .padding([0.0, GAP])
            .on_press(MenuEvent::Select(index))
            .style(move |theme, status| {
                // Iced recreates overlay content before drawing, so the button
                // can use its default status before the first redraw event.
                let status = if status == button::Status::Disabled {
                    button::Status::Active
                } else {
                    status
                };
                let highlighted = active.get() == Some(index);
                let mut style = controls::button_style(
                    ButtonStyle::Selection(highlighted),
                    theme,
                    status,
                );
                style.border.radius = surfaces::MENU_ITEM_RADIUS.into();
                if selected == Some(index) {
                    style.text_color = theme.palette().primary;
                }
                style
            });
        mouse_area(row)
            .on_move(move |_| MenuEvent::Highlight(index))
            .into()
    });
    container(scrollable(column(options)))
        .padding(surfaces::MENU_INSET)
        .style(|theme| surfaces::solid(theme, surfaces::MENU_RADIUS))
        .into()
}

#[derive(Clone, Copy)]
enum MenuEvent {
    Select(usize),
    Highlight(usize),
}

struct Menu<'a, T, M> {
    anchor: Rectangle,
    height: f32,
    active: &'a Cell<Option<usize>>,
    reveal_on_open: &'a mut bool,
    tree: &'a mut widget::Tree,
    content: Element<'a, MenuEvent>,
    options: &'a [T],
    on_select: &'a dyn Fn(T) -> M,
}

impl<T: Clone, M> Menu<'_, T, M> {
    fn key(&self, key: Named, repeat: bool, shell: &mut Shell<'_, M>) -> bool {
        let Some(active) = self.active.get() else {
            return false;
        };
        let next = match key {
            Named::ArrowUp | Named::ArrowLeft => Some(active.saturating_sub(1)),
            Named::ArrowDown | Named::ArrowRight => {
                Some((active + 1).min(self.options.len() - 1))
            }
            Named::Home => Some(0),
            Named::End => Some(self.options.len() - 1),
            Named::Escape => None,
            Named::Enter | Named::Space if !repeat => {
                shell.publish((self.on_select)(self.options[active].clone()));
                None
            }
            _ => return false,
        };
        self.active.set(next);
        shell.capture_event();
        shell.request_redraw();
        true
    }

    fn reveal(&mut self, index: usize, layout: Layout<'_>, renderer: &Renderer) {
        self.content.as_widget_mut().operate(
            self.tree,
            layout,
            renderer,
            &mut Reveal(index),
        );
    }
}

impl<T: Clone, M> overlay::Overlay<M, Theme, Renderer> for Menu<'_, T, M> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let bounds = surfaces::anchored_bounds(
            self.anchor,
            Rectangle::with_size(bounds),
            Size::new(self.anchor.width, self.height),
            Alignment::Leading,
            Side::Below,
        );
        self.tree.diff(self.content.as_widget());
        let node = self
            .content
            .as_widget_mut()
            .layout(
                self.tree,
                renderer,
                &layout::Limits::new(bounds.size(), bounds.size()),
            )
            .move_to(bounds.position());
        if std::mem::take(self.reveal_on_open)
            && let Some(active) = self.active.get()
        {
            self.reveal(active, Layout::new(&node), renderer);
        }
        node
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        if self.active.get().is_none() {
            return;
        }
        if let Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(key),
            repeat,
            ..
        }) = event
            && self.key(*key, *repeat, shell)
        {
            if let Some(active) = self.active.get() {
                self.reveal(active, layout, renderer);
            }
            return;
        }
        let pressed = match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) => cursor.position(),
            Event::Touch(touch::Event::FingerPressed { position, .. }) => Some(*position),
            _ => None,
        };
        if pressed.is_some_and(|point| !layout.bounds().contains(point)) {
            self.active.set(None);
            shell.request_redraw();
            shell.capture_event();
            return;
        }
        let mut messages = Vec::new();
        let mut menu_shell = Shell::new(&mut messages);
        self.content.as_widget_mut().update(
            self.tree,
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            &mut menu_shell,
            &layout.bounds(),
        );
        if menu_shell.is_event_captured() {
            shell.capture_event();
        }
        shell.request_redraw_at(menu_shell.redraw_request());
        for message in messages {
            match message {
                MenuEvent::Select(index) => {
                    self.active.set(None);
                    shell.publish((self.on_select)(self.options[index].clone()));
                    shell.request_redraw();
                }
                MenuEvent::Highlight(index)
                    if matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. })) =>
                {
                    self.active.set(Some(index));
                    shell.request_redraw();
                }
                MenuEvent::Highlight(_) => {}
            }
        }
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        if self.active.get().is_some() {
            self.content.as_widget().draw(
                self.tree,
                renderer,
                theme,
                style,
                layout,
                cursor,
                &layout.bounds(),
            );
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            self.tree,
            layout,
            cursor,
            &layout.bounds(),
            renderer,
        )
    }
}

struct Reveal(usize);

impl widget::Operation for Reveal {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        visit(self);
    }

    fn scrollable(
        &mut self,
        _: Option<&widget::Id>,
        bounds: Rectangle,
        _: Rectangle,
        offset: Vector,
        state: &mut dyn Scrollable,
    ) {
        let row = row_top(self.0);
        let top = row.min(offset.y).max(row + COMPACT_CONTROL - bounds.height);
        if (top - offset.y).abs() > f32::EPSILON {
            state.scroll_to(AbsoluteOffset {
                x: None,
                y: Some(top),
            });
        }
    }
}
