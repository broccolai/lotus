use std::time::Duration;

use crate::{MascotAnimation, MascotFrame, MascotLoopCount};

/// An animation cursor that retains its last displayed frame after playback ends.
pub struct MascotPlayback {
    animation: MascotAnimation,
    frame_index: usize,
    completed_loops: u32,
    finished: bool,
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
        })
    }

    pub fn current_frame(&self) -> &MascotFrame {
        &self.animation.frames[self.frame_index]
    }

    /// The delay before the next transition, or `None` once playback has ended.
    pub fn delay(&self) -> Option<Duration> {
        (!self.finished).then(|| self.current_frame().delay)
    }

    /// Advances at a frame deadline. Returns whether a frame was selected.
    pub fn advance(&mut self) -> bool {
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
