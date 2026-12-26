use lotus_dock::scene::DockPresenter;
use lotus_ui::frame::{FrameOutcome, FramePass, ScheduledSurface};
use lotus_windows::graphics::surface::FrameResult;
use lotus_windows::graphics::{CompositionSurfaceState, SurfaceError};
use lotus_windows::window::DockSurface;

use super::visuals::DockScene;
use crate::error::AppError;

pub(crate) fn frame_outcome(
    result: Result<FrameResult, SurfaceError>,
) -> Result<FrameOutcome, AppError> {
    match result {
        Ok(FrameResult::Presented { needs_animation }) => {
            Ok(FrameOutcome::complete(needs_animation))
        }
        Ok(FrameResult::TargetRecreated) => Ok(FrameOutcome::Retry),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn render_dock(
    pass: &mut FramePass,
    window: &DockSurface,
    surface: &mut ScheduledSurface<CompositionSurfaceState>,
    presenter: &mut DockPresenter,
    scene: &DockScene,
    hover: Option<&lotus_windows::desktop::DragHover>,
) -> Result<(), AppError> {
    let now = pass.sampled_at();
    let visible = window.can_animate();
    if !visible {
        surface.stop_animation();
    }
    pass.render(surface, |surface| {
        let size = surface.size();
        let (presentation, animating, hits) =
            presenter.prepare_at(scene, size.width(), size.height(), now);
        // Any visible dock can drive the final tick that removes a faded item.
        let result =
            surface.render_scene(&presentation, animating || scene.has_departures());
        if matches!(&result, Ok(FrameResult::Presented { .. })) {
            scene.commit_frame(hits);
            if let Some(hover) = hover {
                hover.present(scene);
            }
        }
        frame_outcome(result).map(|frame| frame.with_animation_allowed(visible))
    })
}
