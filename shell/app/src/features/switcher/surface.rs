use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_ui::frame::{FramePass, ScheduledSurface};
use lotus_ui::geometry::NonZeroPhysicalSize;
use lotus_ui::presentation::Presentation;
use lotus_windows::graphics::switcher_surface::SwitcherCompositionSurfaceState;
use lotus_windows::graphics::{DeviceRecovery, DeviceState, SurfaceError, SurfaceSize};
use lotus_windows::window::backdrop;

use crate::error::AppError;
use crate::presentation::render::frame_outcome;

impl super::SwitcherRuntime {
    pub(crate) fn diagnostic_surface_state(&self) -> (bool, bool, bool) {
        let surface = self.surface.as_ref();
        (
            surface.is_some_and(ScheduledSurface::is_dirty),
            surface.is_some_and(ScheduledSurface::is_animating),
            self.session.is_some(),
        )
    }

    pub(crate) const fn presentation_ready(&self) -> bool {
        self.presentation_ready
    }

    pub(crate) fn prepare_presentation(
        &mut self,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        if self.surface.is_some() {
            return Ok(());
        }

        let size = NonZeroPhysicalSize::new(1, 1).expect("warm-up size is nonzero");
        self.ensure_surface(size, graphics)
    }

    pub(super) fn ensure_surface(
        &mut self,
        size: NonZeroPhysicalSize,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let size = SurfaceSize::new(size.width(), size.height())
            .ok_or(AppError::ZeroSizedSurface)?;
        if let Some(surface) = &mut self.surface {
            surface.value_mut().resize(size)?;
            return Ok(());
        }
        let device = graphics.ready().ok_or(AppError::GraphicsUnavailable)?;
        self.surface = Some(ScheduledSurface::new(
            SwitcherCompositionSurfaceState::create(device, self.window.handle(), size)?,
        ));
        self.presentation_ready = false;
        Ok(())
    }

    pub(super) fn resize_surface(
        &mut self,
        size: NonZeroPhysicalSize,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let Some(surface) = &mut self.surface else {
            return Ok(());
        };
        let size = SurfaceSize::new(size.width(), size.height())
            .ok_or(AppError::ZeroSizedSurface)?;
        match surface.value_mut().resize(size) {
            Ok(()) => Ok(()),
            Err(SurfaceError::DeviceLost(loss)) => {
                graphics.mark_lost(loss);
                Ok(())
            }
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) fn invalidate(&mut self) {
        if let Some(surface) = &mut self.surface {
            surface.invalidate();
        }
    }

    pub(crate) fn recover_surface(
        &mut self,
        device: &DeviceRecovery<'_>,
    ) -> Result<(), AppError> {
        self.presentation_ready = false;
        if let Some(surface) = &mut self.surface {
            surface.value_mut().recover(device)?;
        }
        Ok(())
    }

    pub(crate) fn render_frame(&mut self, pass: &mut FramePass) -> Result<(), AppError> {
        if self.session.is_some() && self.scene.is_none() {
            return Err(AppError::InvalidSwitcherScene);
        }

        let now = pass.sampled_at();
        if self.reveal_at.is_some_and(|at| now >= at) {
            self.reveal_at = None;
            if self.settings.use_acrylic {
                backdrop::apply_popup_settings(self.window.handle(), &self.settings);
            }
            self.reconcile_pointer();
            self.invalidate();
        }
        let scene = self.scene.as_ref().filter(|_| self.reveal_at.is_none());
        let Some(surface) = &mut self.surface else {
            if scene.is_some() {
                return Err(AppError::InvalidSwitcherScene);
            }
            return Ok(());
        };
        if scene.is_none() && self.presentation_ready && !surface.is_dirty() {
            surface.stop_animation();
            return Ok(());
        }
        let result = pass.render(surface, |surface| {
            let (presentation, animating) = if let Some(scene) = scene {
                self.motion.present_at(
                    scene,
                    EmbeddedIcon::FluentDismiss,
                    now,
                    lotus_windows::window::reduced_motion(),
                )
            } else {
                (Presentation::new(self.theme.canvas.with_alpha(0.0)), false)
            };
            frame_outcome(surface.render_scene(&presentation, animating))
        });

        self.presentation_ready = result.is_ok() && !surface.is_dirty();
        result
    }
}
