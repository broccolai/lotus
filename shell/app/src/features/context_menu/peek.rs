use std::time::Instant;

use lotus_ui::geometry::PhysicalUnsignedPoint;
use lotus_windows::window::ContextMenuEvent;
use lotus_windows::window::peek::{PeekTarget, PeekWindow, hover_delay};

use super::ContextMenuRuntime;

#[derive(Default)]
pub(super) enum Peek {
    #[default]
    Idle,
    Waiting {
        target: PeekTarget,
        deadline: Instant,
    },
    Showing {
        target: PeekTarget,
        _window: PeekWindow,
    },
}

impl Peek {
    fn target(&self) -> Option<&PeekTarget> {
        match self {
            Self::Idle => None,
            Self::Waiting { target, .. } | Self::Showing { target, .. } => Some(target),
        }
    }
}

impl ContextMenuRuntime {
    pub(crate) fn cancel_peek(&mut self) {
        self.peek = Peek::Idle;
    }

    pub(crate) fn peek_deadline(&self) -> Option<Instant> {
        match self.peek {
            Peek::Waiting { deadline, .. } => Some(deadline),
            _ => None,
        }
    }

    pub(super) fn peek_event(&mut self, event: &ContextMenuEvent) {
        let (x, y) = match *event {
            ContextMenuEvent::PointerMoved { x, y } if self.picker_identity().is_some() => {
                (x, y)
            }
            ContextMenuEvent::RenderRequested => return,
            _ => return self.cancel_peek(),
        };
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
            return self.cancel_peek();
        };
        let point = PhysicalUnsignedPoint::new(x, y);
        // Moving inside one image keeps its original deadline. Scene changes
        // are reconciled separately, including while the pointer is still.
        if self
            .peek
            .target()
            .is_some_and(|target| target.image().1.contains(point))
        {
            return;
        }
        self.cancel_peek();
        let Some((source, image)) = self
            .scene
            .picker_previews()
            .into_iter()
            .find(|(_, image)| image.contains(point))
        else {
            return;
        };
        if self.surface.thumbnails.presented(source, image)
            && let Some(target) = PeekTarget::capture(self.handle(), source, image)
        {
            self.peek = Peek::Waiting {
                target,
                deadline: Instant::now() + hover_delay(),
            };
            self.invalidate();
        }
    }

    pub(super) fn reconcile_peek(&mut self) {
        if let Some(target) = self.peek.target()
            && (!self.scene.picker_previews().contains(&target.image())
                || !self
                    .surface
                    .thumbnails
                    .presented(target.image().0, target.image().1)
                || !target.current())
        {
            self.cancel_peek();
        }
    }

    pub(super) fn advance_peek(&mut self) {
        if self
            .peek_deadline()
            .is_some_and(|deadline| Instant::now() >= deadline)
            && let Peek::Waiting { target, .. } = std::mem::take(&mut self.peek)
            && self
                .surface
                .thumbnails
                .presented(target.image().0, target.image().1)
            && let Some(window) = target.show()
        {
            self.peek = Peek::Showing {
                target,
                _window: window,
            };
        }
    }
}
