use std::cell::{Cell, OnceCell};
use std::time::Instant;

use lotus_dock::auto_hide::{AutoHide, Intent, Reveal};
use lotus_windows::applications::window_tracker::MaximizedDisplays;
use lotus_windows::window::{DockPointer, DockSurface};

use crate::error::AppError;

/// One timestamp and at most one native cursor read for the whole desktop.
pub(crate) struct AutoHideTick<'a> {
    now: Instant,
    pointer: OnceCell<DockPointer>,
    sliding: Cell<bool>,
    enabled: bool,
    popup_open: bool,
    pub(crate) maximized: &'a MaximizedDisplays,
}

impl<'a> AutoHideTick<'a> {
    pub(crate) fn new(
        enabled: bool,
        popup_open: bool,
        maximized: &'a MaximizedDisplays,
    ) -> Self {
        Self {
            now: Instant::now(),
            pointer: OnceCell::new(),
            sliding: Cell::new(false),
            enabled,
            popup_open,
            maximized,
        }
    }

    pub(crate) fn any_sliding(&self) -> bool {
        self.sliding.get()
    }

    pub(crate) fn update(
        &self,
        state: &mut AutoHide,
        surface: &DockSurface,
        maximized: bool,
        force_reveal: bool,
        over_status: impl FnOnce(DockPointer) -> bool,
    ) -> Result<Option<Reveal>, AppError> {
        let intent = if !self.enabled && !maximized {
            Intent::Fixed
        } else if surface.occluded() {
            Intent::Occluded
        } else {
            let pointer = *self.pointer.get_or_init(DockPointer::sample);
            if force_reveal || surface.at_edge(pointer) {
                Intent::Reveal
            } else if self.popup_open
                || surface.contains_pointer(pointer)
                || over_status(pointer)
            {
                Intent::Hold
            } else {
                Intent::Idle
            }
        };
        let frame = state.update(self.now, intent);
        if let Some(frame) = frame {
            surface.apply_reveal(frame)?;
            if frame.sliding() {
                self.sliding.set(true);
            }
        }
        Ok(frame)
    }
}
