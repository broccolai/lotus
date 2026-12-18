use super::procedure::{WindowState, with_window_state};
use crate::platform::windows::native_window::{NativeWindow, WindowLayer, WindowPlacement};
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

#[derive(Clone, Copy)]
pub(super) struct RestingPlacement {
    pub(super) placement: WindowPlacement,
    pub(super) display_bottom: i32,
}

impl RestingPlacement {
    pub(super) fn apply(
        self,
        window: &NativeWindow<WindowState>,
        layer: WindowLayer,
        radius: u32,
        progress: f32,
    ) -> Result<(), NativeError> {
        let travel = self.display_bottom.saturating_sub(self.placement.y).max(0);
        let offset = offset_pixels(travel, progress);
        let placement = WindowPlacement {
            y: self.placement.y.saturating_add(offset),
            show: false,
            ..self.placement
        };
        let visible_height = self
            .display_bottom
            .saturating_sub(placement.y)
            .clamp(0, placement.height);
        // Clip before moving so a stacked monitor never receives the sliding surface.
        super::procedure::apply_auto_hide_region(window.hwnd(), radius, visible_height);
        window.place_at_layer(layer, placement)?;
        window
            .state()
            .sliding_dock_top
            .set((offset > 0).then_some(self.placement.y));
        super::procedure::apply_auto_hide_region(window.hwnd(), radius, visible_height);
        Ok(())
    }
}

#[allow(clippy::cast_possible_truncation)]
fn offset_pixels(travel: i32, progress: f32) -> i32 {
    // Nonnegative i32 travel multiplied by a unit interval remains within i32 bounds.
    (f64::from(travel) * (1.0 - f64::from(progress.clamp(0.0, 1.0)))).round() as i32
}
