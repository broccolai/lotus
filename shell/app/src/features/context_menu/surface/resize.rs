use std::time::{Duration, Instant};

use lotus_core::settings::WindowPickerStyle;
use lotus_ui::geometry::{DpiScale, NonZeroPhysicalSize};
use lotus_ui::motion::Motion;
use lotus_windows::window::{
    ContextMenuWindow, PopupAlignment, SignedPoint, reduced_motion,
};

use super::{AppError, ContextMenuScene};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Placement {
    anchor: SignedPoint,
    alignment: PopupAlignment,
    dpi: DpiScale,
    area: NonZeroPhysicalSize,
    picker: Option<WindowPickerStyle>,
}

#[derive(Clone, Copy)]
pub(super) struct PopupLayout {
    placement: Placement,
    pub(super) current: NonZeroPhysicalSize,
    from: NonZeroPhysicalSize,
    target: NonZeroPhysicalSize,
    progress: Motion,
}

impl PopupLayout {
    pub(super) fn prepare(
        previous: Option<Self>,
        anchor: SignedPoint,
        alignment: PopupAlignment,
        scene: &mut ContextMenuScene,
        dpi: DpiScale,
        area: NonZeroPhysicalSize,
    ) -> Self {
        let target = scene.layout_for_display(dpi, area);
        let placement = Placement {
            anchor,
            alignment,
            dpi,
            area,
            picker: scene.picker_style(),
        };
        let mut layout = Self {
            placement,
            current: target,
            from: target,
            target,
            progress: Motion::new(0.0, Duration::from_millis(140)),
        };
        let Some(old) = previous.filter(|old| old.placement == placement) else {
            return layout;
        };
        // Paging changes the arrow lanes. Never move them over a live preview.
        // Give recent labels their measured width immediately.
        let from = if scene.has_recent_rows() {
            NonZeroPhysicalSize::new(target.width(), old.current.height()).unwrap_or(target)
        } else if scene.picker_style().is_some()
            && scene.picker_navigation() == Some((false, false))
        {
            old.current
        } else {
            return layout;
        };
        if old.target == target {
            return old;
        }
        if from != target
            && target.width() <= area.width()
            && target.height() <= area.height()
            && from.width() <= area.width()
            && from.height() <= area.height()
            && !reduced_motion()
        {
            layout.current = from;
            layout.from = from;
        }
        layout
    }

    pub(super) fn resizing(self) -> bool {
        self.current != self.target
    }

    pub(super) fn finish(&mut self) {
        self.progress.snap(1.0);
    }

    pub(super) fn advance(
        &mut self,
        now: Instant,
        window: &mut ContextMenuWindow,
        scene: &mut ContextMenuScene,
    ) -> Result<(), AppError> {
        self.progress.retarget(1.0, now, reduced_motion());
        let next = between(self.from, self.target, self.progress.sample(now));
        if next == self.current {
            return Ok(());
        }
        let placement = self.placement;
        self.current = window.prepare_at(
            placement.anchor,
            placement.alignment,
            true,
            |dpi, area| {
                if dpi != placement.dpi || area != placement.area {
                    self.placement.dpi = dpi;
                    self.placement.area = area;
                    self.target = scene.layout_for_display(dpi, area);
                    return self.target;
                }
                next
            },
        )?;
        scene.set_viewport(self.current);
        Ok(())
    }
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation,
    reason = "Interpolate bounded physical pixels and round within the two display sizes"
)]
fn between(
    from: NonZeroPhysicalSize,
    to: NonZeroPhysicalSize,
    progress: f32,
) -> NonZeroPhysicalSize {
    let edge = |a: u32, b: u32| {
        let delta = (a.abs_diff(b) as f32 * progress.clamp(0.0, 1.0)).round() as u32;
        if a < b {
            a.saturating_add(delta).min(b)
        } else {
            a.saturating_sub(delta).max(b)
        }
    };
    NonZeroPhysicalSize::new(
        edge(from.width(), to.width()),
        edge(from.height(), to.height()),
    )
    .unwrap_or(to)
}
