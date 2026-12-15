//! Keyboard focus for Iced controls whose default focus is pointer-based.

use iced::advanced::widget::operation::Focusable as _;
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer, widget};
use iced::keyboard::key::Named;
use iced::{
    Border, Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector,
    keyboard, mouse, overlay,
};
use lotus_framework_core::theme::metrics::CONTROL_RADIUS;

pub(crate) fn action<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    message: M,
) -> Element<'a, M> {
    named_action(content, message, None)
}

pub(crate) fn named_action<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    message: M,
    id: Option<widget::Id>,
) -> Element<'a, M> {
    action_with_outline(content, message, id, CONTROL_RADIUS)
}

pub(crate) fn action_with_outline<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    message: M,
    id: Option<widget::Id>,
    radius: f32,
) -> Element<'a, M> {
    activation(content, message, id, radius, None)
}

pub(crate) fn named_action_with_color<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    message: M,
    id: Option<widget::Id>,
    color: Option<Color>,
) -> Element<'a, M> {
    activation(content, message, id, CONTROL_RADIUS, color)
}

fn activation<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    message: M,
    id: Option<widget::Id>,
    radius: f32,
    color: Option<Color>,
) -> Element<'a, M> {
    Element::new(Control {
        content,
        keys: Keys::Activate(message, radius, color),
        id,
        popup_trigger: false,
    })
}

pub(crate) fn popup_trigger<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    message: M,
    id: widget::Id,
    color: Option<Color>,
) -> Element<'a, M> {
    Element::new(Control {
        content,
        keys: Keys::Activate(message, CONTROL_RADIUS, color),
        id: Some(id),
        popup_trigger: true,
    })
}

pub(crate) fn adjust<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    decrease: M,
    increase: M,
) -> Element<'a, M> {
    Element::new(Control {
        content,
        keys: Keys::Adjust { decrease, increase },
        id: None,
        popup_trigger: false,
    })
}

pub(crate) struct Segments<M> {
    pub focused_index: usize,
    pub selected: M,
    pub previous: M,
    pub next: M,
    pub first: M,
    pub last: M,
}

pub(crate) fn segments<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    actions: Segments<M>,
) -> Element<'a, M> {
    Element::new(Control {
        content,
        keys: Keys::Segments(actions),
        id: None,
        popup_trigger: false,
    })
}

pub(crate) fn input_arrows<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    previous: M,
    next: M,
) -> Element<'a, M> {
    Element::new(Control {
        content,
        keys: Keys::Input { previous, next },
        id: None,
        popup_trigger: false,
    })
}

pub(crate) enum CancelInput {
    Escape,
    EscapeOrBlur,
}

pub(crate) fn cancel_input<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    cancel: M,
    when: CancelInput,
) -> Element<'a, M> {
    Element::new(Control {
        content,
        keys: Keys::CancelInput { cancel, when },
        id: None,
        popup_trigger: false,
    })
}

#[derive(Default)]
struct State {
    focus: Focus,
    input_focused: bool,
    reset_child: bool,
}

#[derive(Default, PartialEq, Eq)]
enum Focus {
    #[default]
    None,
    Pointer,
    Keyboard,
}

impl widget::operation::Focusable for State {
    fn is_focused(&self) -> bool {
        self.focus != Focus::None
    }
    fn focus(&mut self) {
        self.focus = Focus::Keyboard;
    }
    fn unfocus(&mut self) {
        self.focus = Focus::None;
    }
}

enum Keys<M> {
    Activate(M, f32, Option<Color>),
    Adjust { decrease: M, increase: M },
    Segments(Segments<M>),
    Input { previous: M, next: M },
    CancelInput { cancel: M, when: CancelInput },
}

impl<M: Clone> Keys<M> {
    fn handle(
        &self,
        key: Named,
        repeat: bool,
        focused: bool,
        shell: &mut Shell<'_, M>,
    ) -> bool {
        let message = match (self, key) {
            (Self::Activate(action, ..), Named::Enter | Named::Space) if focused => {
                (!repeat).then_some(action)
            }
            (Self::Adjust { decrease, .. }, Named::ArrowDown | Named::ArrowLeft) => {
                focused.then_some(decrease)
            }
            (Self::Adjust { increase, .. }, Named::ArrowUp | Named::ArrowRight) => {
                focused.then_some(increase)
            }
            (Self::Segments(actions), key) if focused => match key {
                Named::ArrowLeft | Named::ArrowUp => Some(&actions.previous),
                Named::ArrowRight | Named::ArrowDown => Some(&actions.next),
                Named::Home => Some(&actions.first),
                Named::End => Some(&actions.last),
                Named::Enter | Named::Space => (!repeat).then_some(&actions.selected),
                _ => return false,
            },
            (Self::Input { previous, .. }, Named::ArrowUp) if focused => Some(previous),
            (Self::Input { next, .. }, Named::ArrowDown) if focused => Some(next),
            (Self::CancelInput { cancel, .. }, Named::Escape) if focused => Some(cancel),
            _ => return false,
        };
        if let Some(message) = message {
            shell.publish(message.clone());
        }
        if focused {
            shell.capture_event();
        }
        true
    }
}

struct Control<'a, M> {
    content: Element<'a, M>,
    keys: Keys<M>,
    id: Option<widget::Id>,
    popup_trigger: bool,
}

impl<M> Control<'_, M> {
    fn child_focused(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
    ) -> bool {
        let mut scan = FocusedInput(false);
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            layout,
            renderer,
            &mut scan,
        );
        scan.0
    }
}

impl<M: Clone> Widget<M, Theme, Renderer> for Control<'_, M> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::default())
    }

    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        if std::mem::take(&mut tree.state.downcast_mut::<State>().reset_child) {
            tree.children[0] = widget::Tree::new(&self.content);
        } else {
            tree.diff_children(std::slice::from_ref(&self.content));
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
        if !matches!(self.keys, Keys::Input { .. } | Keys::CancelInput { .. }) {
            operation.focusable(
                self.id.as_ref(),
                layout.bounds(),
                tree.state.downcast_mut::<State>(),
            );
        }
        if self.popup_trigger {
            operation.custom(
                self.id.as_ref(),
                layout.bounds(),
                &mut crate::popup::Trigger,
            );
            return;
        }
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
        let cancels_input = matches!(self.keys, Keys::CancelInput { .. });
        let input_focused = (cancels_input
            || (matches!(self.keys, Keys::Input { .. })
                && matches!(
                    event,
                    Event::Keyboard(keyboard::Event::KeyPressed {
                        key: keyboard::Key::Named(Named::ArrowUp | Named::ArrowDown),
                        ..
                    })
                )))
            && self.child_focused(tree, layout, renderer);
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Window(iced::window::Event::Unfocused) => {
                state.unfocus();
                if !cancels_input {
                    state.reset_child = true;
                    shell.invalidate_widgets();
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if state.focus == Focus::Keyboard {
                    state.unfocus();
                    shell.request_redraw();
                }
                if matches!(self.keys, Keys::Adjust { .. }) {
                    state.focus =
                        if cursor.is_over(layout.bounds()) && cursor.is_over(*viewport) {
                            Focus::Pointer
                        } else {
                            Focus::None
                        };
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(_))
            | Event::Touch(iced::touch::Event::FingerLifted { .. })
                if state.reset_child =>
            {
                return;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key),
                repeat,
                ..
            }) if self.keys.handle(
                *key,
                *repeat,
                state.is_focused() || input_focused,
                shell,
            ) =>
            {
                return;
            }
            _ => {}
        }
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
        if let Keys::CancelInput {
            cancel,
            when: CancelInput::EscapeOrBlur,
        } = &self.keys
        {
            let cancel = cancel.clone();
            let previously_focused = state.input_focused || input_focused;
            let focused = !matches!(event, Event::Window(iced::window::Event::Unfocused))
                && self.child_focused(tree, layout, renderer);
            tree.state.downcast_mut::<State>().input_focused = focused;
            if previously_focused && !focused {
                shell.publish(cancel);
            }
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if tree.state.downcast_ref::<State>().focus == Focus::Keyboard {
            let bounds = match &self.keys {
                Keys::Segments(actions) => layout
                    .children()
                    .nth(actions.focused_index)
                    .map_or_else(|| layout.bounds(), |segment| segment.bounds()),
                _ => layout.bounds(),
            };
            let (radius, color) = match &self.keys {
                Keys::Activate(_, radius, color) => (*radius, *color),
                _ => (CONTROL_RADIUS, None),
            };
            let color = color.unwrap_or_else(|| theme.palette().primary);
            draw_rounded_outline(renderer, color, bounds, radius);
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

pub(crate) fn draw_outline(renderer: &mut Renderer, theme: &Theme, bounds: Rectangle) {
    draw_rounded_outline(renderer, theme.palette().primary, bounds, CONTROL_RADIUS);
}

fn draw_rounded_outline(
    renderer: &mut Renderer,
    color: Color,
    bounds: Rectangle,
    radius: f32,
) {
    use renderer::Renderer as _;
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            border: Border::default().color(color).width(1).rounded(radius),
            ..renderer::Quad::default()
        },
        Color::TRANSPARENT,
    );
}

struct FocusedInput(bool);

impl widget::Operation for FocusedInput {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        visit(self);
    }

    fn focusable(
        &mut self,
        _: Option<&widget::Id>,
        _: Rectangle,
        state: &mut dyn widget::operation::Focusable,
    ) {
        self.0 |= state.is_focused();
    }
}
