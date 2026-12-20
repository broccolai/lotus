#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameTrigger {
    Changes,
    AnimationTick,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameOutcome {
    Complete { continues_animation: bool },
    Retry,
}

impl FrameOutcome {
    pub const fn complete(continues_animation: bool) -> Self {
        Self::Complete {
            continues_animation,
        }
    }

    #[must_use]
    pub const fn with_animation_allowed(self, allowed: bool) -> Self {
        match self {
            Self::Complete {
                continues_animation,
            } => Self::complete(continues_animation && allowed),
            Self::Retry => Self::Retry,
        }
    }
}

pub struct ScheduledSurface<T> {
    value: T,
    dirty: bool,
    animating: bool,
}

impl<T> ScheduledSurface<T> {
    pub fn new(value: T) -> Self {
        Self {
            value,
            dirty: true,
            animating: false,
        }
    }

    pub fn value(&self) -> &T {
        &self.value
    }

    pub fn value_mut(&mut self) -> &mut T {
        self.invalidate();
        &mut self.value
    }

    pub fn replace(&mut self, value: T) -> T {
        self.dirty = true;
        self.animating = false;
        std::mem::replace(&mut self.value, value)
    }

    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    pub fn stop_animation(&mut self) {
        self.animating = false;
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn is_animating(&self) -> bool {
        self.animating
    }
}

pub struct FramePass {
    sampled_at: std::time::Instant,
    trigger: FrameTrigger,
    animation_active: bool,
    retry_pending: bool,
}

impl FramePass {
    pub fn new(trigger: FrameTrigger) -> Self {
        Self {
            sampled_at: std::time::Instant::now(),
            trigger,
            animation_active: false,
            retry_pending: false,
        }
    }

    pub fn sampled_at(&self) -> std::time::Instant {
        self.sampled_at
    }

    pub fn animation_active(&self) -> bool {
        self.animation_active
    }

    pub fn retry_pending(&self) -> bool {
        self.retry_pending
    }

    pub fn render<T, E, F>(
        &mut self,
        surface: &mut ScheduledSurface<T>,
        render: F,
    ) -> Result<(), E>
    where
        F: FnOnce(&mut T) -> Result<FrameOutcome, E>,
    {
        let should_render = surface.dirty
            || (self.trigger == FrameTrigger::AnimationTick && surface.animating);

        if !should_render {
            self.animation_active |= surface.animating;
            return Ok(());
        }

        match render(&mut surface.value)? {
            FrameOutcome::Complete {
                continues_animation,
            } => {
                surface.dirty = false;
                surface.animating = continues_animation;
                self.animation_active |= continues_animation;
            }
            FrameOutcome::Retry => {
                self.retry_pending = true;
                surface.dirty = true;
                self.animation_active = true;
            }
        }
        Ok(())
    }
}
