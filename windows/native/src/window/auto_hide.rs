use std::cell::Cell;

use lotus_dock::auto_hide::Reveal;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use super::SignedPoint;
use super::procedure::{WindowState, with_window_state};
use crate::window::display::ScreenArea;
use crate::window::native::{Activation, NativeWindow, WindowLayer, WindowPlacement};
use crate::{NativeError, WindowHandle};

impl WindowHandle {
    /// A popup outlives the slide. Leave room for the fully revealed dock.
    pub fn dock_popup_y(self, visible_top: i32, dpi: u32) -> i32 {
        let mut top = visible_top;
        with_window_state(self.raw(), |state| {
            top = state.sliding_dock_top.get().unwrap_or(visible_top);
        });
        top.saturating_sub(lotus_dock::popup::dock_gap(dpi))
    }
}

/// A single screen-space cursor observation shared across the whole dock.
#[derive(Clone, Copy, Default)]
pub struct DockPointer(Option<SignedPoint>);

impl DockPointer {
    pub fn sample() -> Self {
        let mut point = POINT::default();
        // SAFETY: GetCursorPos writes a single stack-owned POINT.
        Self(
            unsafe { GetCursorPos(&raw mut point) }
                .ok()
                .map(|()| SignedPoint {
                    x: point.x,
                    y: point.y,
                }),
        )
    }
}

/// Native state shared by the app dock, independent strips and monitor replicas.
/// The resting display stays authoritative even while the HWND crosses an edge.
pub struct DockSurface {
    pub(super) window: NativeWindow<WindowState>,
    pub(super) resting: Cell<Option<RestingPlacement>>,
    occluded: Cell<bool>,
    reveal: Cell<Reveal>,
}

impl DockSurface {
    pub(super) fn new(window: NativeWindow<WindowState>) -> Self {
        Self {
            window,
            resting: Cell::new(None),
            occluded: Cell::new(false),
            reveal: Cell::new(Reveal::Visible),
        }
    }

    pub(super) fn place(
        &self,
        placement: WindowPlacement,
        display: ScreenArea,
        radius: u32,
    ) -> Result<(), NativeError> {
        let resting = RestingPlacement {
            placement,
            display,
            radius,
        };
        self.window.state().set_corner_radius(radius);
        resting.apply(&self.window, self.layer(), None, self.reveal.get())?;
        self.resting.set(Some(resting));
        Ok(())
    }

    fn layer(&self) -> WindowLayer {
        if self.occluded.get() {
            WindowLayer::Bottom
        } else {
            WindowLayer::Topmost
        }
    }

    pub fn handle(&self) -> WindowHandle {
        self.window.handle()
    }

    pub fn client_to_screen(&self, point: SignedPoint) -> Result<SignedPoint, NativeError> {
        let mut native = POINT {
            x: point.x,
            y: point.y,
        };
        unsafe { ClientToScreen(self.window.hwnd(), &raw mut native) }.ok()?;
        Ok(SignedPoint {
            x: native.x,
            y: native.y,
        })
    }

    pub fn drag_threshold(&self) -> (u32, u32) {
        crate::window::interaction::drag_threshold(self.window.hwnd())
    }

    pub fn can_animate(&self) -> bool {
        self.window.is_visible() && !self.occluded()
    }

    pub fn occluded(&self) -> bool {
        self.occluded.get()
    }

    pub(super) fn set_occluded(&self, occluded: bool) -> Result<bool, NativeError> {
        let changed = self.occluded.get() != occluded;
        if changed && occluded {
            crate::window::interaction::release_pointer(self.window.hwnd());
        }
        let layer = if occluded {
            WindowLayer::Bottom
        } else {
            WindowLayer::Topmost
        };
        if self.reveal.get() == Reveal::Hidden {
            if changed {
                self.window.set_layer(layer)?;
            }
        } else if changed || !self.window.is_visible() {
            self.window.present_at_layer(layer)?;
        }
        self.occluded.set(occluded);
        Ok(changed)
    }

    pub(super) fn set_visible(&self, requested: bool) -> bool {
        let visible = requested && self.reveal.get() != Reveal::Hidden;
        if visible == self.window.is_visible() {
            return false;
        }
        if visible {
            self.window.reveal(Activation::KeepInactive);
        } else {
            self.window.hide();
        }
        true
    }

    pub fn reveal(&self) -> Reveal {
        self.reveal.get()
    }

    pub fn apply_reveal(&self, frame: Reveal) -> Result<(), NativeError> {
        let previous = self.reveal.get();
        if previous == frame {
            return Ok(());
        }
        // Hide before parking at rest. Move into place before showing again.
        if frame == Reveal::Hidden {
            self.window.hide();
        }
        if let Some(resting) = self.resting.get() {
            resting.apply(&self.window, self.layer(), Some(previous), frame)?;
        }
        self.reveal.set(frame);
        if previous == Reveal::Hidden {
            self.set_visible(true);
        }
        Ok(())
    }

    fn pointer(&self, pointer: DockPointer) -> Option<(SignedPoint, RestingPlacement)> {
        let point = pointer.0?;
        let resting = self.resting.get()?;
        let bounds = resting.display;
        ((bounds.left..bounds.right).contains(&point.x)
            && (bounds.top..bounds.bottom).contains(&point.y))
        .then_some((point, resting))
    }

    pub fn at_edge(&self, pointer: DockPointer) -> bool {
        self.pointer(pointer).is_some_and(|(point, resting)| {
            point.y == resting.display.bottom.saturating_sub(1)
        })
    }

    pub fn contains_pointer(&self, pointer: DockPointer) -> bool {
        self.pointer(pointer).is_some_and(|(point, resting)| {
            let rect = resting.placement;
            point.y >= rect.y
                && (rect.x..rect.x.saturating_add(rect.width)).contains(&point.x)
        })
    }
}

fn progress(reveal: Reveal) -> f32 {
    match reveal {
        Reveal::Hidden | Reveal::Visible => 1.0,
        Reveal::Sliding(value) => value,
    }
}

#[derive(Clone, Copy)]
pub(super) struct RestingPlacement {
    pub(super) placement: WindowPlacement,
    pub(super) display: ScreenArea,
    pub(super) radius: u32,
}

impl RestingPlacement {
    fn offset(self, frame: Reveal) -> i32 {
        let travel = self.display.bottom.saturating_sub(self.placement.y).max(0);
        offset_pixels(travel, progress(frame))
    }

    fn apply(
        self,
        window: &NativeWindow<WindowState>,
        layer: WindowLayer,
        previous: Option<Reveal>,
        frame: Reveal,
    ) -> Result<(), NativeError> {
        let offset = self.offset(frame);
        let old_offset = previous.map(|old| self.offset(old));
        if old_offset == Some(offset) {
            return Ok(());
        }
        let placement = WindowPlacement {
            y: self.placement.y.saturating_add(offset),
            show: false,
            ..self.placement
        };
        let visible_height = self
            .display
            .bottom
            .saturating_sub(placement.y)
            .clamp(0, placement.height);
        // Shrink the clip before moving down. Expand it only after moving up,
        // otherwise the newly exposed pixels briefly land on the screen below.
        let clip = || {
            super::procedure::apply_auto_hide_region(
                window.hwnd(),
                self.radius,
                visible_height,
            );
        };
        if old_offset.is_none_or(|old| old < offset) {
            clip();
        }
        window.place_at_layer(layer, placement)?;
        window
            .state()
            .sliding_dock_top
            .set((offset > 0).then_some(self.placement.y));
        // A fresh placement can also change size or DPI during the move.
        if old_offset.is_none_or(|old| old > offset) {
            clip();
        }
        Ok(())
    }
}

#[allow(clippy::cast_possible_truncation)]
fn offset_pixels(travel: i32, progress: f32) -> i32 {
    // Nonnegative i32 travel multiplied by a unit interval remains within i32 bounds.
    (f64::from(travel) * (1.0 - f64::from(progress.clamp(0.0, 1.0)))).round() as i32
}
