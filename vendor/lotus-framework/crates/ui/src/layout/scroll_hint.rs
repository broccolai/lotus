//! Passive thumb and bottom-edge cues; scroll position and focus remain owned by the child.
use iced::advanced::widget::operation::Scrollable;
use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Widget, layout, renderer, widget,
};
use iced::time::{Duration, Instant};
use iced::widget::scrollable;
use iced::{
    Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, gradient,
    mouse, overlay,
};
use lotus_framework_core::theme::WORKSPACE_SURFACE_OPACITY;

use super::{SCROLLBAR_GAP, SCROLLBAR_WIDTH};
use crate::motion::Slide;
use crate::theme;

const THUMB_WIDTH: f32 = 3.0;
const ACTIVE_WIDTH: f32 = 6.0;
const LINGER: Duration = Duration::from_millis(750);

pub(crate) struct Area<'a, M> {
    scroll: scrollable::Scrollable<'a, M>,
    hit_width: f32,
}

impl<'a, M: 'a> Area<'a, M> {
    pub(super) fn new(content: impl Into<Element<'a, M>>, spacing: Option<f32>) -> Self {
        // Leave track clicks, grabbing, scroll offsets and focus to Iced. The
        // narrow visual thumb never changes the hit area or content width.
        // Edge-to-edge lists have no spare gutter next to row actions.
        let hit_width = if spacing.is_some() {
            SCROLLBAR_WIDTH
        } else {
            SCROLLBAR_GAP
        };
        let bar = scrollable::Scrollbar::default()
            .width(hit_width)
            .scroller_width(ACTIVE_WIDTH);
        let scroll = scrollable(content)
            .width(Length::Fill)
            .direction(scrollable::Direction::Vertical(bar))
            .style(|theme, status| {
                let mut style = scrollable::default(theme, status);
                style.vertical_rail.background = None;
                style.vertical_rail.border = iced::Border::default();
                style.vertical_rail.scroller.background = Color::TRANSPARENT.into();
                style.vertical_rail.scroller.border = iced::Border::default();
                style
            });
        let scroll = if let Some(gap) = spacing {
            scroll.spacing(gap)
        } else {
            scroll
        };
        Self { scroll, hit_width }
    }

    pub(crate) fn id(self, id: impl Into<widget::Id>) -> Self {
        Self {
            scroll: self.scroll.id(id),
            ..self
        }
    }

    pub(crate) fn height(self, height: impl Into<Length>) -> Self {
        Self {
            scroll: self.scroll.height(height),
            ..self
        }
    }

    pub(crate) fn on_scroll(self, f: impl Fn(scrollable::Viewport) -> M + 'a) -> Self {
        Self {
            scroll: self.scroll.on_scroll(f),
            ..self
        }
    }
}

impl<'a, M: 'a> From<Area<'a, M>> for Element<'a, M> {
    fn from(area: Area<'a, M>) -> Self {
        Element::new(Hint {
            content: area.scroll.into(),
            decoration: Decoration::Thumb(area.hit_width),
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ScrollSurface {
    Canvas,
    Pane,
    Utility,
}

pub(crate) fn with_scroll_hint<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    surface: ScrollSurface,
) -> Element<'a, M> {
    Element::new(Hint {
        content: content.into(),
        decoration: Decoration::Edge(surface),
    })
}

#[derive(Clone, Copy)]
enum Decoration {
    Thumb(f32),
    Edge(ScrollSurface),
}

struct Hint<'a, M> {
    content: Element<'a, M>,
    decoration: Decoration,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Metrics {
    bounds: Rectangle,
    content_height: f32,
    offset: f32,
}

#[derive(Default)]
struct Scan(Option<Metrics>);

impl widget::Operation for Scan {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn widget::Operation)) {
        if self.0.is_none() {
            operate(self);
        }
    }

    fn scrollable(
        &mut self,
        _: Option<&widget::Id>,
        bounds: Rectangle,
        content: Rectangle,
        offset: Vector,
        _: &mut dyn Scrollable,
    ) {
        if self.0.is_none() {
            self.0 = Some(Metrics {
                bounds,
                content_height: content.height,
                offset: offset.y,
            });
        }
    }
}

impl<M> Hint<'_, M> {
    fn measure(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
    ) {
        let mut scan = Scan::default();
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            layout,
            renderer,
            &mut scan,
        );
        // Keep geometry relative to this wrapper. A parent may position the node
        // after layout; the first paint must not rely on receiving an input event.
        tree.state.downcast_mut::<State>().metrics =
            scan.0.map_or_else(Metrics::default, |mut state| {
                state.bounds.x -= layout.bounds().x;
                state.bounds.y -= layout.bounds().y;
                state
            });
    }
}

impl<M> Widget<M, Theme, Renderer> for Hint<'_, M> {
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
        let node =
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, limits);
        self.measure(tree, Layout::new(&node), renderer);
        node
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            layout,
            renderer,
            operation,
        );
        self.measure(tree, layout, renderer);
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
        let previous = tree.state.downcast_ref::<State>().metrics;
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
        self.measure(tree, layout, renderer);
        let state = tree.state.downcast_mut::<State>();
        if let Decoration::Thumb(hit_width) = self.decoration {
            let bounds = layout.bounds();
            let over = cursor
                .position_in(bounds)
                .is_some_and(|p| p.x >= bounds.width - hit_width);
            state.update(event, bounds, over, previous, shell);
        }
        if previous != state.metrics {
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        let state = tree.state.downcast_ref::<State>();
        let surface = match self.decoration {
            Decoration::Thumb(hit_width) => {
                state.draw(renderer, theme, layout.bounds(), viewport, hit_width);
                return;
            }
            Decoration::Edge(surface) => surface,
        };
        let state = &state.metrics;
        if state.content_height - state.bounds.height - state.offset <= 0.5 {
            return;
        }
        let bounds = Rectangle {
            x: state.bounds.x + layout.bounds().x,
            y: state.bounds.y + layout.bounds().y,
            ..state.bounds
        };
        let Some(visible) = bounds.intersection(viewport) else {
            return;
        };
        let height = 20.0_f32.min(visible.height / 3.0);
        let bounds = Rectangle {
            x: visible.x,
            y: visible.y + visible.height - height,
            width: (visible.width - SCROLLBAR_WIDTH - SCROLLBAR_GAP).max(0.0),
            height,
        };
        // The native backdrop under a translucent canvas is unknown. Preserve it
        // with a quiet neutral shade rather than painting the canvas tint twice.
        let color = if theme.palette().background.a < 1.0
            && !matches!(surface, ScrollSurface::Utility)
        {
            Color::BLACK.scale_alpha(0.12)
        } else {
            match surface {
                ScrollSurface::Canvas => theme.palette().background,
                ScrollSurface::Pane => {
                    let base = theme.palette().background;
                    let blend =
                        |channel| channel + (1.0 - channel) * WORKSPACE_SURFACE_OPACITY;
                    Color {
                        r: blend(base.r),
                        g: blend(base.g),
                        b: blend(base.b),
                        ..base
                    }
                }
                ScrollSurface::Utility => theme::chrome(theme),
            }
        };
        let fill = gradient::Linear::new(iced::Radians(std::f32::consts::PI))
            .add_stop(0.0, color.scale_alpha(0.0))
            .add_stop(1.0, color);
        renderer.with_layer(visible, |renderer| {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    ..renderer::Quad::default()
                },
                fill,
            );
        });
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

#[derive(Default)]
struct State {
    metrics: Metrics,
    hide_at: Option<Instant>,
    dragging: bool,
    visibility: Slide,
    expansion: Slide,
}

impl State {
    fn update<M>(
        &mut self,
        event: &Event,
        bounds: Rectangle,
        over: bool,
        previous: Metrics,
        shell: &mut Shell<'_, M>,
    ) {
        let metrics = self.metrics;
        if metrics.content_height <= bounds.height {
            *self = Self {
                metrics,
                ..Self::default()
            };
            return;
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over => {
                self.dragging = true;
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Window(iced::window::Event::Unfocused) => self.dragging = false,
            _ => {}
        }
        if (previous.offset - metrics.offset).abs() > f32::EPSILON {
            self.hide_at = Some(Instant::now() + LINGER);
        }
        let Event::Window(iced::window::Event::RedrawRequested(now)) = event else {
            return;
        };
        let expanded = over || self.dragging;
        let scrolling = self.hide_at.is_some_and(|at| at > *now);
        let visible = self
            .visibility
            .advance(*now, f32::from(expanded || scrolling));
        let moving = self.expansion.advance(*now, f32::from(expanded));
        if visible || moving {
            shell.request_redraw();
        } else if let Some(at) = self.hide_at.filter(|at| *at > *now) {
            shell.request_redraw_at(at);
        }
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        bounds: Rectangle,
        viewport: &Rectangle,
        hit_width: f32,
    ) {
        let alpha = self.visibility.position(0.0);
        if alpha <= 0.0 || self.metrics.content_height <= bounds.height {
            return;
        }
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        let expanded = self.expansion.position(0.0);
        let width = THUMB_WIDTH + (ACTIVE_WIDTH - THUMB_WIDTH) * expanded;
        let ratio = bounds.height / self.metrics.content_height;
        let height = (bounds.height * ratio).max(2.0).min(bounds.height);
        let thumb = Rectangle {
            x: bounds.x + bounds.width - f32::midpoint(hit_width, width),
            y: bounds.y + (self.metrics.offset * ratio).clamp(0.0, bounds.height - height),
            width,
            height,
        };
        renderer.with_layer(clip, |renderer| {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: thumb,
                    border: iced::Border::default().rounded(width / 2.0),
                    snap: true,
                    ..renderer::Quad::default()
                },
                theme
                    .palette()
                    .text
                    .scale_alpha(alpha * (0.36 + 0.30 * expanded)),
            );
        });
    }
}
