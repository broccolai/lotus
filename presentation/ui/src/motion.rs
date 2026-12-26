//! Scalar presentation motion. The caller owns the frame clock and redraws.

use std::time::{Duration, Instant};

/// An interruptible transition that settles within one duration of the last
/// target change. Use the same timestamp for retargeting and drawing a frame.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    duration: Duration,
    started: Option<Instant>,
    from: f32,
    target: f32,
    // Velocity in units per transition duration, shared by every segment.
    velocity: f32,
}

impl Motion {
    pub const fn new(value: f32, duration: Duration) -> Self {
        Self {
            duration,
            started: None,
            from: value,
            target: value,
            velocity: 0.0,
        }
    }

    pub const fn target(&self) -> f32 {
        self.target
    }

    pub fn snap(&mut self, value: f32) {
        *self = Self::new(value, self.duration);
    }

    /// Repeating a target leaves its deadline intact. Reducing motion also
    /// stops an already running transition to that same target.
    pub fn retarget(&mut self, target: f32, now: Instant, reduced_motion: bool) {
        if reduced_motion || self.duration.is_zero() {
            self.snap(target);
        } else if (self.target - target).abs() > 0.0 {
            (self.from, self.velocity) = self.state(now);
            self.target = target;
            self.started =
                ((self.from - target).abs() > 0.0 || self.velocity != 0.0).then_some(now);
        }
    }

    pub fn sample(&self, now: Instant) -> f32 {
        self.state(now).0
    }

    /// Request another frame only while this is true.
    pub fn animating(&self, now: Instant) -> bool {
        self.elapsed(now).is_some()
    }

    fn elapsed(&self, now: Instant) -> Option<Duration> {
        let elapsed = now.saturating_duration_since(self.started?);
        (elapsed < self.duration).then_some(elapsed)
    }

    fn state(&self, now: Instant) -> (f32, f32) {
        let Some(elapsed) = self.elapsed(now) else {
            return (self.target, 0.0);
        };
        if elapsed.is_zero() {
            return (self.from, self.velocity);
        }

        // The fourth power brings position and velocity to rest together.
        // Differentiate the same curve to carry momentum across interruptions.
        let t = elapsed.as_secs_f32() / self.duration.as_secs_f32();
        let remaining = 1.0 - t;
        let offset = self.from - self.target;
        let slope = self.velocity + 4.0 * offset;
        let position = self.target + remaining.powi(4) * (offset + t * slope);
        let velocity = remaining.powi(3) * (self.velocity - 5.0 * t * slope);
        (position, velocity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reversal_keeps_momentum_and_repeated_frames_keep_the_deadline() {
        let start = Instant::now();
        let duration = Duration::from_millis(160);
        let turn = start + duration / 4;
        let mut motion = Motion::new(0.0, duration);
        motion.retarget(1.0, start, false);
        let position = motion.sample(turn);
        motion.retarget(0.0, turn, false);
        assert_eq!(motion.sample(turn).to_bits(), position.to_bits());
        assert!(motion.sample(turn + Duration::from_millis(1)) > position);

        motion.retarget(0.0, turn + duration / 2, false);
        assert!(motion.animating(turn + duration / 2));
        assert!(!motion.animating(turn + duration));
        assert_eq!(motion.sample(turn + duration).to_bits(), 0.0_f32.to_bits());
    }

    #[test]
    fn reduced_motion_cancels_an_unchanged_target_immediately() {
        let start = Instant::now();
        let mut motion = Motion::new(0.0, Duration::from_millis(120));
        motion.retarget(1.0, start, false);
        let now = start + Duration::from_millis(20);
        motion.retarget(1.0, now, true);
        assert!(!motion.animating(now));
        assert_eq!(motion.sample(now).to_bits(), 1.0_f32.to_bits());
    }
}
