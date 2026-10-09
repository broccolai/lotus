use std::time::{Duration, Instant};

use crate::{MascotAnimation, MascotFrame, MascotLoopCount};

/// An animation cursor that retains its last displayed frame after playback ends.
pub struct MascotPlayback {
    animation: MascotAnimation,
    frame_index: usize,
    completed_loops: u32,
    finished: bool,
    deadline: Option<Instant>,
}

impl MascotPlayback {
    pub fn new(animation: MascotAnimation) -> Option<Self> {
        if animation.frames.is_empty()
            || matches!(animation.loop_count, MascotLoopCount::Finite(0))
        {
            return None;
        }
        Some(Self {
            animation,
            frame_index: 0,
            completed_loops: 0,
            finished: false,
            deadline: None,
        })
    }

    pub fn current_frame(&self) -> &MascotFrame {
        &self.animation.frames[self.frame_index]
    }

    /// The delay before the next transition, or `None` once playback has ended.
    pub fn delay(&self) -> Option<Duration> {
        (!self.finished).then(|| self.current_frame().delay)
    }

    /// Keeps the current frame's deadline stable across presentation refreshes.
    /// Pausing discards the deadline; resuming displays the frame for its full delay.
    pub fn deadline(&mut self, visible: bool, now: Instant) -> Option<Instant> {
        if !visible || self.finished {
            self.deadline = None;
        } else if self.deadline.is_none() {
            self.deadline = now.checked_add(self.current_frame().delay);
        }
        self.deadline
    }

    /// Ignores cancelled, early and already-consumed timer notifications.
    pub fn advance_if_due(&mut self, now: Instant) -> bool {
        if self.deadline.is_none_or(|deadline| now < deadline) {
            return false;
        }
        let advanced = self.advance();
        self.deadline(true, now);
        advanced
    }

    /// Advances at a frame deadline. Returns whether a frame was selected.
    pub fn advance(&mut self) -> bool {
        self.deadline = None;
        if self.finished {
            return false;
        }
        let next = self.frame_index + 1;
        if next < self.animation.frames.len() {
            self.frame_index = next;
            return true;
        }
        self.completed_loops = self.completed_loops.saturating_add(1);
        if matches!(self.animation.loop_count, MascotLoopCount::Finite(count) if self.completed_loops >= count)
        {
            self.finished = true;
            return false;
        }
        self.frame_index = 0;
        true
    }
}
