//! One transition per display. All strips on that display share its sample.
use std::time::{Duration, Instant};

const HIDE_DELAY: Duration = Duration::from_millis(450);
const SLIDE: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reveal {
    Hidden,
    Sliding(f32),
    Visible,
}

impl Reveal {
    pub const fn sliding(self) -> bool {
        matches!(self, Self::Sliding(_))
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Intent {
    Fixed,
    Occluded,
    Reveal,
    Hold,
    Idle,
}

pub struct AutoHide {
    frame: Reveal,
    last_interaction: Instant,
    motion: Option<Motion>,
}

struct Motion {
    start: Instant,
    from: f32,
    opening: bool,
}

impl Motion {
    fn sample(&self, now: Instant) -> Reveal {
        let target = f32::from(self.opening);
        let distance = target - self.from;
        let duration = SLIDE.mul_f32(distance.abs());
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= duration {
            return if self.opening {
                Reveal::Visible
            } else {
                Reveal::Hidden
            };
        }
        let remaining = 1.0 - elapsed.as_secs_f32() / duration.as_secs_f32();
        Reveal::Sliding((target - distance * remaining.powi(3)).clamp(0.0, 1.0))
    }
}

impl AutoHide {
    pub fn new(now: Instant) -> Self {
        Self {
            frame: Reveal::Visible,
            last_interaction: now,
            motion: None,
        }
    }

    pub const fn frame(&self) -> Reveal {
        self.frame
    }

    /// Only edge contact or an explicit request may wake a parked strip.
    /// Ordinary hover and open menus can keep an already visible dock open.
    pub fn update(&mut self, now: Instant, intent: Intent) -> Option<Reveal> {
        let previous = self.frame;
        if matches!(intent, Intent::Fixed | Intent::Occluded) {
            self.motion = None;
            self.last_interaction = now;
            if intent == Intent::Fixed || previous != Reveal::Hidden {
                self.frame = Reveal::Visible;
            }
        } else {
            let reveal = intent == Intent::Reveal;
            let interacting =
                reveal || (previous != Reveal::Hidden && intent == Intent::Hold);
            if interacting {
                self.last_interaction = now;
            }
            let opening = interacting
                || now.saturating_duration_since(self.last_interaction) < HIDE_DELAY;
            let opening = opening && (previous != Reveal::Hidden || reveal);
            let target = if opening {
                Reveal::Visible
            } else {
                Reveal::Hidden
            };
            let retarget = self
                .motion
                .as_ref()
                .map_or(previous != target, |motion| motion.opening != opening);
            if retarget {
                let from = match self
                    .motion
                    .as_ref()
                    .map_or(previous, |motion| motion.sample(now))
                {
                    Reveal::Visible => 1.0,
                    Reveal::Hidden => 0.0,
                    Reveal::Sliding(progress) => progress,
                };
                self.motion = Some(Motion {
                    start: now,
                    from,
                    opening,
                });
            }
            if let Some(motion) = &self.motion {
                self.frame = motion.sample(now);
                if !self.frame.sliding() {
                    self.motion = None;
                }
            }
        }
        (self.frame != previous || self.frame.sliding()).then_some(self.frame)
    }
}
