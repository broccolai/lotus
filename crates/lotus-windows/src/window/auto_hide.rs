use crate::NativeError;
use crate::platform::windows::native_window::{NativeWindow, WindowLayer, WindowPlacement};

#[derive(Clone, Copy)]
pub(super) struct RestingPlacement {
    pub(super) placement: WindowPlacement,
    pub(super) display_bottom: i32,
}

impl RestingPlacement {
    pub(super) fn apply<State>(
        self,
        window: &NativeWindow<State>,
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
        super::procedure::apply_auto_hide_region(window.hwnd(), radius, visible_height);
        Ok(())
    }
}

#[allow(clippy::cast_possible_truncation)]
fn offset_pixels(travel: i32, progress: f32) -> i32 {
    // Nonnegative i32 travel multiplied by a unit interval remains within i32 bounds.
    (f64::from(travel) * (1.0 - f64::from(progress.clamp(0.0, 1.0)))).round() as i32
}
