use std::time::Instant;

use lotus_core::settings::DockSettings;
use lotus_search::scene::{LauncherScene, SearchPresentation};
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_ui::frame::{FramePass, ScheduledSurface};
use lotus_windows::graphics::launcher_surface::LauncherCompositionSurfaceState;
use lotus_windows::graphics::surface::HiddenSurfaceTrim;
use lotus_windows::graphics::{DeviceRecovery, DeviceState, SurfaceError, SurfaceSize};
use lotus_windows::window::{
    DismissRequest, SearchEvent, SearchPlacement, SearchWindow, backdrop, reduced_motion,
};

use crate::error::AppError;
use crate::presentation::render::frame_outcome;

/// Owns the native Search window and its optional composition surface.
///
/// Launcher scene, search interaction, and presentation state remain in
/// `LauncherRuntime`. This type only commits that state to the native surface.
pub(super) struct LauncherSurface {
    window: SearchWindow,
    surface: Option<ScheduledSurface<LauncherCompositionSurfaceState>>,
    trim: HiddenSurfaceTrim,
    presentation_ready: bool,
    visible: bool,
    last_applied_size: Option<SurfaceSize>,
    child_popup_open: bool,
}

impl super::LauncherRuntime {
    pub(crate) fn surface_trim_deadline(&self) -> Option<Instant> {
        self.surface.trim.deadline()
    }

    pub(crate) fn trim_hidden_surface(&mut self, now: Instant) -> Result<(), AppError> {
        let host = &mut self.surface;
        if host.trim.take_due(now, host.visible)
            && let Some(surface) = &mut host.surface
        {
            host.presentation_ready = false;
            surface.value_mut().resize(HiddenSurfaceTrim::warm_size())?;
        }
        Ok(())
    }
}

impl LauncherSurface {
    pub(super) const fn new(window: SearchWindow) -> Self {
        Self {
            window,
            surface: None,
            trim: HiddenSurfaceTrim::new(),
            presentation_ready: false,
            visible: false,
            last_applied_size: None,
            child_popup_open: false,
        }
    }

    pub(super) const fn is_visible(&self) -> bool {
        self.visible
    }

    pub(super) fn has_graphics_surface(&self) -> bool {
        self.surface.is_some()
    }

    pub(super) const fn presentation_ready(&self) -> bool {
        self.presentation_ready
    }

    pub(super) fn diagnostic_state(&self) -> (bool, bool, bool) {
        let surface = self.surface.as_ref();
        (
            surface.is_some_and(ScheduledSurface::is_dirty),
            surface.is_some_and(ScheduledSurface::is_animating),
            self.visible,
        )
    }

    pub(super) fn dpi(&self) -> u32 {
        self.window.dpi()
    }

    pub(super) fn open(
        &mut self,
        placement: &SearchPlacement,
        size: lotus_search::scene::LauncherSize,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let surface_size = surface_size(size)?;
        self.ensure_surface(surface_size, graphics)?;
        if graphics.ready().is_none() {
            return Err(AppError::GraphicsUnavailable);
        }
        // The host abandons the entire presentation on failure, including
        // any timers started by a partially successful native open.
        self.window.open(placement, size.width(), size.height())?;
        self.trim.cancel();
        self.visible = true;
        self.last_applied_size = Some(surface_size);
        Ok(())
    }

    pub(super) fn prepare_hidden(
        &mut self,
        size: lotus_search::scene::LauncherSize,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let size = surface_size(size)?;
        self.ensure_surface(size, graphics)?;
        self.trim.schedule(size, Instant::now());
        Ok(())
    }

    pub(super) fn apply_geometry(
        &mut self,
        placement: &SearchPlacement,
        desired: lotus_search::scene::LauncherSize,
        graphics: &mut DeviceState,
        force_placement: bool,
    ) -> Result<(), AppError> {
        let size = surface_size(desired)?;
        let size_changed = self.last_applied_size != Some(size);
        if size_changed || force_placement {
            self.window
                .apply_geometry(placement, desired.width(), desired.height())?;
        }
        if size_changed && let Some(surface) = &mut self.surface {
            resize_surface(graphics, surface.value_mut(), size)?;
        }
        self.last_applied_size = Some(size);
        Ok(())
    }

    pub(super) fn resize(
        &mut self,
        graphics: &mut DeviceState,
        width: u32,
        height: u32,
    ) -> Result<bool, AppError> {
        let Some(size) = SurfaceSize::new(width, height) else {
            return Ok(false);
        };
        // A queued resize from the previous opening must not regrow a
        // trimmed hidden surface. Opening always prepares its current size.
        if !self.visible || self.last_applied_size == Some(size) {
            return Ok(false);
        }
        let Some(surface) = &mut self.surface else {
            return Ok(false);
        };
        resize_surface(graphics, surface.value_mut(), size)?;
        self.last_applied_size = Some(size);
        Ok(true)
    }

    pub(super) fn hide(&mut self) {
        self.window.hide();
        self.visible = false;
        if let Some(surface) = &self.surface {
            self.trim.schedule(surface.value().size(), Instant::now());
        }
        self.last_applied_size = None;
        self.child_popup_open = false;
        self.stop_animation();
    }

    pub(super) fn suspend_for_child_popup(&mut self) {
        self.child_popup_open = true;
        self.window.suspend_for_child_popup();
    }

    pub(super) fn resume_after_child_popup_if_visible(&mut self, restore_focus: bool) {
        self.child_popup_open = false;
        if self.visible {
            self.window.resume_after_child_popup(restore_focus);
            if restore_focus {
                self.focus_if_visible();
            }
        }
    }

    pub(super) fn focus_if_visible(&mut self) {
        if self.visible && !self.child_popup_open {
            let _ = self.window.focus();
        }
    }

    pub(super) fn accepts_dismiss(&self, request: DismissRequest) -> bool {
        self.window.accepts_dismiss(request)
    }

    pub(super) fn use_material(&self, settings: &DockSettings) {
        backdrop::apply_popup_settings(self.window.handle(), settings);
    }

    pub(super) fn invalidate(&mut self) {
        if let Some(surface) = &mut self.surface {
            surface.invalidate();
        }
    }

    pub(super) fn stop_animation(&mut self) {
        if let Some(surface) = &mut self.surface {
            surface.stop_animation();
        }
    }

    pub(super) fn discard(&mut self) {
        self.trim.cancel();
        self.surface = None;
        self.presentation_ready = false;
        self.last_applied_size = None;
    }

    pub(super) fn recover(&mut self, device: &DeviceRecovery<'_>) -> Result<(), AppError> {
        self.presentation_ready = false;
        if let Some(surface) = &mut self.surface {
            surface.value_mut().recover(device)?;
        }
        Ok(())
    }

    pub(super) fn render_frame(
        &mut self,
        pass: &mut FramePass,
        scene: &mut LauncherScene<EmbeddedIcon>,
        presentation: Option<&mut SearchPresentation>,
    ) -> Result<(), AppError> {
        let surface = self
            .surface
            .as_mut()
            .ok_or(AppError::InvalidLauncherScene)?;
        let now = pass.sampled_at();
        let result = pass.render(surface, |surface| {
            if !self.visible && surface.size() == HiddenSurfaceTrim::warm_size() {
                let blank = lotus_ui::presentation::Presentation::new(
                    scene.theme().canvas.with_alpha(0.0),
                );
                return frame_outcome(surface.render_scene(&blank, 1.0, 1.0, false));
            }
            let motion =
                presentation.map(|motion| motion.sample(scene, now, reduced_motion));
            let content = scene.render_presentation(EmbeddedIcon::FluentSearch);
            let result = surface.render_scene(
                &content,
                1.0,
                motion.map_or(1.0, |frame| frame.opacity),
                motion.is_some_and(|frame| frame.animating),
            );
            frame_outcome(result).map(|frame| frame.with_animation_allowed(self.visible))
        });
        self.presentation_ready = result.is_ok() && !surface.is_dirty();
        result
    }

    pub(super) fn discard_result_pointer(&self) {
        self.window.discard_result_pointer();
    }

    pub(super) fn drain_events_up_to(
        &self,
        limit: usize,
    ) -> lotus_windows::window::InteractionEvents<SearchEvent> {
        self.window.drain_events_up_to(limit)
    }

    pub(super) fn has_pending_events(&self) -> bool {
        self.window.has_pending_events()
    }

    fn ensure_surface(
        &mut self,
        size: SurfaceSize,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        if let Some(surface) = &mut self.surface {
            resize_surface(graphics, surface.value_mut(), size)?;
            return Ok(());
        }

        let device = graphics.ready().ok_or(AppError::GraphicsUnavailable)?;
        self.surface = Some(ScheduledSurface::new(
            LauncherCompositionSurfaceState::create(device, self.window.handle(), size)?,
        ));
        self.presentation_ready = false;
        Ok(())
    }
}

fn surface_size(size: lotus_search::scene::LauncherSize) -> Result<SurfaceSize, AppError> {
    SurfaceSize::new(size.width(), size.height()).ok_or(AppError::ZeroSizedSurface)
}

fn resize_surface(
    graphics: &mut DeviceState,
    surface: &mut LauncherCompositionSurfaceState,
    size: SurfaceSize,
) -> Result<(), AppError> {
    match surface.resize(size) {
        Ok(()) => Ok(()),
        Err(SurfaceError::DeviceLost(loss)) => {
            graphics.mark_lost(loss);
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}
