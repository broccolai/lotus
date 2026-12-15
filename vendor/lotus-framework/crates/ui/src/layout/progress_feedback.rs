//! Value-only animation frames; the consumer owns event identity and timing.
use iced::widget::{canvas, container, row, stack};
use iced::{Center, Element, Fill, Point, Rectangle, Renderer, Theme, mouse};
use lotus_framework_core::theme::metrics::{CONTROL, GAP, PROGRESS_ROW_HEIGHT};

use super::progress_row::progress_row_emphasis;
use super::{ProgressRow, ProgressRowOptions};

/// Decorative feedback for a normalized phase supplied by the caller.
#[derive(Clone, Copy, Debug)]
pub enum ProgressAnimation {
    Pickup(f32),
    Complete(f32),
}

impl ProgressAnimation {
    fn phase(self) -> f32 {
        match self {
            Self::Pickup(phase) | Self::Complete(phase) => phase.clamp(0.0, 1.0),
        }
    }
}

/// A confirmed gain can stay visible even when animation is disabled.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProgressFeedback {
    pub gain: u32,
    pub animation: Option<ProgressAnimation>,
}

/// A passive tracker row with a stationary identity glyph.
/// The enclosing tracker frame owns the horizontal inset.
pub fn feedback_progress_row<'a, M: 'a>(
    entry: ProgressRow<'a, M>,
    identity: Element<'a, M>,
    feedback: ProgressFeedback,
) -> Element<'a, M> {
    let options = ProgressRowOptions::default();
    let animation = feedback.animation;
    let glyph = container(identity)
        .center_x(CONTROL)
        .center_y(PROGRESS_ROW_HEIGHT);
    let flash = animation.map_or(0.0, |animation| {
        (animation.phase() * std::f32::consts::PI).sin()
            * if matches!(animation, ProgressAnimation::Complete(_)) {
                1.0
            } else {
                0.3
            }
    });
    let content = row![
        glyph,
        container(progress_row_emphasis(entry, options, flash, feedback.gain)).width(Fill),
    ]
    .spacing(GAP)
    .align_y(Center)
    .height(PROGRESS_ROW_HEIGHT);
    // Artwork, glow and counter share the enclosing frame's content edges.
    stack![
        canvas(Glow(animation))
            .width(Fill)
            .height(PROGRESS_ROW_HEIGHT),
        content,
    ]
    .width(Fill)
    .height(PROGRESS_ROW_HEIGHT)
    .into()
}

struct Glow(Option<ProgressAnimation>);

impl<M> canvas::Program<M> for Glow {
    type State = ();

    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let Some(animation) = self.0 else {
            return Vec::new();
        };
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let complete = matches!(animation, ProgressAnimation::Complete(_));
        let phase = animation.phase();
        let strength = (phase * std::f32::consts::PI).sin().max(0.0);
        let expansion = 0.5
            + phase
                * if complete {
                    2.0
                } else {
                    1.0
                };
        for spread in [3.0, 2.0, 1.0, 0.0] {
            let outset = expansion + spread;
            let side = lotus_framework_core::theme::metrics::CONTROL + 2.0 * outset;
            let origin =
                Point::new(CONTROL / 2.0 - side / 2.0, (bounds.height - side) / 2.0);
            let glow = canvas::Path::rounded_rectangle(
                origin,
                iced::Size::new(side, side),
                (lotus_framework_core::theme::metrics::CONTROL_RADIUS + outset).into(),
            );
            frame.fill(
                &glow,
                theme.palette().primary.scale_alpha(
                    strength
                        * if complete {
                            0.04
                        } else {
                            0.025
                        }
                        / (1.0 + spread * 0.5),
                ),
            );
        }
        vec![frame.into_geometry()]
    }
}
