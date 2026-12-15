//! Finite presentation feedback that preserves layout, focus and hit targets.
mod hover;
pub(crate) use hover::row_hover;
use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer,
    widget,
};
use iced::time::{Duration, Instant};
use iced::widget::canvas;
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};
use lotus_framework_core::theme::metrics::{CONTROL_RADIUS, PANEL_RADIUS};

pub(crate) const REVEAL: Duration = Duration::from_millis(140);
const CONTROL_TRANSITION: Duration = Duration::from_millis(160);

/// Paint a passive marker at a scalar position. The host control owns all
/// input. A missing target clears continuity, e.g. when leaving a rail group.
pub(crate) struct Indicator<F> {
    pub target: Option<f32>,
    pub paint: F,
}

impl<M, F> canvas::Program<M> for Indicator<F>
where
    F: Fn(&mut canvas::Frame, &Theme, Size, f32),
{
    type State = Slide;

    fn update(
        &self,
        state: &mut Slide,
        event: &canvas::Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        let Event::Window(iced::window::Event::RedrawRequested(now)) = event else {
            return None;
        };
        let Some(target) = self.target else {
            *state = Slide::default();
            return None;
        };
        state
            .advance(*now, target)
            .then(canvas::Action::request_redraw)
    }

    fn draw(
        &self,
        state: &Slide,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let Some(target) = self.target else {
            return Vec::new();
        };
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        (self.paint)(&mut frame, theme, bounds.size(), state.position(target));
        vec![frame.into_geometry()]
    }
}

/// A local, interruptible transition. Sample only on redraw so input frequency
/// cannot change its speed. The first frame always presents the actual value.
#[derive(Default)]
pub(crate) struct Slide {
    position: Option<f32>,
    flight: Option<Flight>,
}

struct Flight {
    from: f32,
    to: f32,
    start: Instant,
}

impl Slide {
    pub(crate) fn position(&self, target: f32) -> f32 {
        self.position.unwrap_or(target)
    }

    pub(crate) fn advance(&mut self, now: Instant, target: f32) -> bool {
        let current = self.position(target);
        if (current - target).abs() <= f32::EPSILON {
            self.position = Some(target);
            self.flight = None;
            return false;
        }

        let flight = match &mut self.flight {
            Some(active) if (active.to - target).abs() <= f32::EPSILON => active,
            other => other.insert(Flight {
                from: current,
                to: target,
                start: now,
            }),
        };

        let elapsed = now.saturating_duration_since(flight.start);
        if elapsed >= CONTROL_TRANSITION {
            self.position = Some(target);
            self.flight = None;
            return false;
        }
        let t = elapsed.as_secs_f32() / CONTROL_TRANSITION.as_secs_f32();
        self.position = Some(target + (flight.from - target) * (1.0 - t).powi(3));
        true
    }
}

/// Finite paint feedback. Only an explicit arrival plays on first mount.
pub fn feedback<'a, M: 'a>(
    value: impl Into<String>,
    kind: Feedback,
    content: Element<'a, M>,
) -> Element<'a, M> {
    Element::new(Region {
        value: value.into(),
        kind,
        highlight_radius: PANEL_RADIUS,
        content,
        underlay: None,
    })
}

/// Reveal a new control over its previous appearance without changing its input target.
pub fn reveal<'a, M: 'a>(
    value: impl Into<String>,
    previous: Element<'a, M>,
    content: Element<'a, M>,
) -> Element<'a, M> {
    Element::new(Region {
        value: value.into(),
        kind: Feedback::Highlight,
        highlight_radius: CONTROL_RADIUS,
        content,
        underlay: Some(previous),
    })
}

#[derive(Clone, Copy)]
pub enum Feedback {
    Highlight,
    Completion,
    /// Enter once on mount when the supplied value is nonempty.
    Arrival,
    /// Settle a changed readout without displaying intermediate numbers.
    Value,
    /// A small, one-shot scale change for a passive glyph inside a fixed target.
    Settle,
}

impl Feedback {
    fn transform(self, bounds: Rectangle, phase: f32) -> Option<iced::Transformation> {
        match self {
            Self::Settle => Some(settle_transform(bounds, phase)),
            Self::Arrival => Some(iced::Transformation::translate(
                0.0,
                4.0 * (1.0 - phase).powi(3),
            )),
            Self::Value => Some(iced::Transformation::translate(
                0.0,
                2.0 * (1.0 - phase).powi(3),
            )),
            Self::Completion | Self::Highlight => None,
        }
    }

    const fn duration(self) -> Duration {
        match self {
            Self::Arrival => Duration::from_millis(280),
            Self::Value => Duration::from_millis(220),
            Self::Settle => Duration::from_millis(320),
            Self::Highlight | Self::Completion => Duration::from_millis(520),
        }
    }
}

fn settle_transform(bounds: Rectangle, phase: f32) -> iced::Transformation {
    // Start and end at rest so selection never makes a glyph snap smaller.
    let scale = 1.0 + 0.04 * (std::f32::consts::PI * phase).sin().powi(2);
    let center = bounds.center();
    iced::Transformation::translate(center.x * (1.0 - scale), center.y * (1.0 - scale))
        * iced::Transformation::scale(scale)
}

struct Region<'a, M> {
    underlay: Option<Element<'a, M>>,
    highlight_radius: f32,
    value: String,
    kind: Feedback,
    content: Element<'a, M>,
}
struct State {
    value: String,
    playback: Option<Playback>,
}

#[derive(Default)]
struct Playback {
    started: Option<Instant>,
    elapsed: Duration,
}
impl<M> Widget<M, Theme, Renderer> for Region<'_, M> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }
    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State {
            value: self.value.clone(),
            playback: (matches!(self.kind, Feedback::Arrival) && !self.value.is_empty())
                .then(Playback::default),
        })
    }
    fn children(&self) -> Vec<widget::Tree> {
        let mut children = vec![widget::Tree::new(&self.content)];
        if let Some(previous) = &self.underlay {
            children.push(widget::Tree::new(previous));
        }
        children
    }
    fn diff(&self, tree: &mut widget::Tree) {
        let state = tree.state.downcast_mut::<State>();
        if state.value != self.value {
            state.value.clone_from(&self.value);
            state.playback = (!self.value.is_empty()).then(Playback::default);
        }
        if let Some(previous) = &self.underlay {
            tree.diff_children(&[&self.content, previous]);
        } else {
            tree.diff_children(&[&self.content]);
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
        if let Some(previous) = &mut self.underlay {
            previous
                .as_widget_mut()
                .layout(&mut tree.children[1], renderer, limits);
        }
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
        let state = tree.state.downcast_mut::<State>();
        // Sample once per frame so layout time and pointer events never
        // consume the opening frames of a short acknowledgement.
        if let Some(playback) = &mut state.playback
            && let Event::Window(iced::window::Event::RedrawRequested(now)) = event
        {
            playback.elapsed =
                now.saturating_duration_since(*playback.started.get_or_insert(*now));
            if playback.elapsed < self.kind.duration() {
                shell.request_redraw();
            } else {
                state.playback = None;
            }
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
        let draw = |renderer: &mut Renderer| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
        };
        let Some(playback) = &tree.state.downcast_ref::<State>().playback else {
            draw(renderer);
            return;
        };
        let elapsed = playback.elapsed.as_secs_f32();
        let progress = elapsed / self.kind.duration().as_secs_f32();
        if let Some(transform) = self.kind.transform(layout.bounds(), progress) {
            renderer.with_transformation(transform, draw);
            return;
        }
        renderer.with_layer(*viewport, |renderer| {
            let phase = (elapsed / REVEAL.as_secs_f32()).min(1.0);
            if let Some(previous) = &self.underlay
                && phase < 1.0
            {
                previous.as_widget().draw(
                    &tree.children[1],
                    renderer,
                    theme,
                    style,
                    layout,
                    cursor,
                    viewport,
                );
                let mut reveal = layout.bounds();
                reveal.height *= phase;
                renderer.with_layer(reveal, draw);
            } else {
                draw(renderer);
            }

            let bounds = layout.bounds();
            let color = theme.palette().primary.scale_alpha(0.3 * (1.0 - progress));
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: iced::Border {
                        color,
                        width: 1.0,
                        radius: if matches!(self.kind, Feedback::Completion) {
                            (bounds.width / 2.0).into()
                        } else {
                            self.highlight_radius.into()
                        },
                    },
                    ..renderer::Quad::default()
                },
                color.scale_alpha(0.2),
            );
            if matches!(self.kind, Feedback::Completion) {
                for step in 0..20_u16 {
                    let t = f32::from(step) / 20.0;
                    if t > (progress / 0.4).min(1.0) {
                        break;
                    }
                    let (x, y) = if t < 0.35 {
                        (-7.0 + t * 20.0, t * 20.0)
                    } else {
                        (t * 20.0 - 7.0, 14.0 - t * 20.0)
                    };
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: Rectangle::new(
                                iced::Point::new(
                                    bounds.center_x() + x,
                                    bounds.center_y() + y,
                                ),
                                Size::new(2.0, 2.0),
                            ),
                            ..renderer::Quad::default()
                        },
                        theme.palette().primary.scale_alpha(1.0 - progress),
                    );
                }
            }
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
