//! A small paint-only shift towards the trigger. Layout, focus and hit
//! testing always use the final panel bounds.
use iced::advanced::Shell;
use iced::time::{Duration, Instant};
use iced::{Event, Rectangle, Vector, mouse, touch, window};
use lotus_framework_core::theme::metrics::UNIT;

use super::{Dismiss, Position};
use crate::motion::REVEAL;

const RETREAT: Duration = Duration::from_millis(80);

#[derive(Default)]
pub(super) struct PanelMotion {
    phase: Phase,
    travel: f32,
}

#[derive(Default)]
enum Phase {
    #[default]
    Static,
    Opening(Option<Instant>),
    Closing(Instant, Dismiss, f32),
}

impl PanelMotion {
    pub(super) fn open(position: Option<Position>) -> Self {
        match position {
            Some(Position::Rail | Position::Anchored(_)) => Self {
                phase: Phase::Opening(None),
                travel: 1.0,
            },
            _ => Self::default(),
        }
    }

    // Only the host's cancellable dismissals can retreat. Committed actions,
    // panel switches, missing anchors and focus loss take effect immediately.
    pub(super) fn dismiss(&mut self, reason: Dismiss) -> bool {
        if !matches!(reason, Dismiss::Outside | Dismiss::Escape) {
            return false;
        }
        self.phase = Phase::Closing(Instant::now(), reason, self.travel);
        true
    }

    pub(super) fn update<M>(
        &mut self,
        event: &Event,
        shell: &mut Shell<'_, M>,
    ) -> Option<Dismiss> {
        // Never hold an outside press past release or depend on a redraw
        // after losing focus. The host consumes the matching release.
        if let Phase::Closing(_, reason, _) = self.phase
            && matches!(
                event,
                Event::Window(window::Event::Unfocused)
                    | Event::Mouse(mouse::Event::ButtonReleased(_))
                    | Event::Touch(
                        touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. }
                    )
            )
        {
            self.phase = Phase::Static;
            return Some(reason);
        }
        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            return None;
        };
        match &mut self.phase {
            Phase::Static => return None,
            Phase::Opening(start) => {
                let elapsed = now.saturating_duration_since(*start.get_or_insert(*now));
                let t = (elapsed.as_secs_f32() / REVEAL.as_secs_f32()).min(1.0);
                self.travel = (1.0 - t).powi(3);
                if elapsed >= REVEAL {
                    self.phase = Phase::Static;
                    return None;
                }
            }
            Phase::Closing(start, reason, from) => {
                let elapsed = now.saturating_duration_since(*start);
                if elapsed >= RETREAT {
                    let reason = *reason;
                    self.phase = Phase::Static;
                    return Some(reason);
                }
                let t = elapsed.as_secs_f32() / RETREAT.as_secs_f32();
                self.travel = *from + (1.0 - *from) * t * t;
            }
        }
        shell.request_redraw();
        None
    }

    pub(super) fn translation(
        &self,
        position: Position,
        anchor: Option<Rectangle>,
        bounds: Rectangle,
    ) -> Vector {
        let Some(anchor) = anchor else {
            return Vector::ZERO;
        };
        let distance = UNIT * self.travel;
        match position {
            Position::Centered => Vector::ZERO,
            Position::Rail => Vector::new(-distance, 0.0),
            Position::Anchored(_) if bounds.center_y() < anchor.center_y() => {
                Vector::new(0.0, distance)
            }
            Position::Anchored(_) => Vector::new(0.0, -distance),
        }
    }
}
