use lotus_dock::scene::DockPresenter;
use lotus_ui::frame::ScheduledSurface;
use lotus_windows::graphics::{CompositionSurfaceState, DeviceState, SurfaceSize};
use lotus_windows::window::{DockEvent, DockWindow};

use crate::error::AppError;
use crate::features::dock::DockRuntime;
use crate::presentation::layout::resize_surface;
use crate::presentation::render::render_dock;
use crate::presentation::visuals::surface_size;

/// Owns the native primary dock window and its matching composition surface.
///
/// Animation history stays with this window, just as it does for each replica.
pub(crate) struct PrimaryDock {
    window: DockWindow,
    surface: ScheduledSurface<CompositionSurfaceState>,
    presenter: DockPresenter,
    presentation_ready: bool,
    input_revision: u64,
}

impl PrimaryDock {
    pub(crate) fn create(
        graphics: &DeviceState,
        window: DockWindow,
        model: &DockRuntime,
    ) -> Result<Self, AppError> {
        let size = Self::place(&window, model)?;
        let device = graphics.ready().ok_or(AppError::GraphicsUnavailable)?;
        let surface = CompositionSurfaceState::create(device, window.handle(), size)?;

        Ok(Self {
            window,
            surface: ScheduledSurface::new(surface),
            presenter: DockPresenter::default(),
            presentation_ready: false,
            input_revision: model.interaction_revision(),
        })
    }

    pub(crate) const fn window(&self) -> &DockWindow {
        &self.window
    }

    // An input batch can span multiple passes. Discard only pointer requests
    // from the previous layout, preserving pending resize and animation events.
    fn sync_input(&mut self, model: &mut DockRuntime) {
        if self.input_revision != model.interaction_revision() {
            self.input_revision = model.interaction_revision();
            if self.window.discard_pending_input() && model.cancel_pointer() {
                self.invalidate();
            }
        }
    }

    pub(crate) fn drain_events_up_to(
        &mut self,
        model: &mut DockRuntime,
        limit: usize,
    ) -> Vec<DockEvent> {
        self.sync_input(model);
        self.window.drain_events_up_to(limit).collect()
    }

    pub(crate) fn resize_for_model(
        &mut self,
        graphics: &mut DeviceState,
        model: &DockRuntime,
    ) -> Result<(), AppError> {
        let size = Self::place(&self.window, model)?;
        self.apply_surface_size(graphics, size)
    }

    fn place(window: &DockWindow, model: &DockRuntime) -> Result<SurfaceSize, AppError> {
        let size = model.scene().desired_size();
        window.resize_content(size.width(), size.height(), model.settings())?;
        Ok(surface_size(size))
    }

    pub(crate) fn resize_surface(
        &mut self,
        graphics: &mut DeviceState,
        size: SurfaceSize,
    ) -> Result<(), AppError> {
        // A queued WM_SIZE can describe the suggested DPI rectangle even
        // after the dock model has placed the window at its final size.
        if self.window.client_size()? != (size.width(), size.height()) {
            return Ok(());
        }
        self.apply_surface_size(graphics, size)
    }

    fn apply_surface_size(
        &mut self,
        graphics: &mut DeviceState,
        size: SurfaceSize,
    ) -> Result<(), AppError> {
        self.presentation_ready = false;
        resize_surface(graphics, self.surface.value_mut(), size)
    }

    pub(crate) fn render_in_frame(
        &mut self,
        pass: &mut lotus_ui::frame::FramePass,
        model: &mut DockRuntime,
    ) -> Result<(), AppError> {
        self.sync_input(model);
        render_dock(
            pass,
            self.window.surface(),
            &mut self.surface,
            &mut self.presenter,
            model.scene(),
            self.window.drag_hover(),
        )?;
        self.presentation_ready = !self.surface.is_dirty();
        Ok(())
    }

    pub(crate) fn invalidate(&mut self) {
        self.surface.invalidate();
    }

    pub(crate) fn stop_animation(&mut self) {
        self.surface.stop_animation();
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.surface.is_dirty()
    }

    pub(crate) fn is_animating(&self) -> bool {
        self.surface.is_animating()
    }

    pub(crate) const fn presentation_ready(&self) -> bool {
        self.presentation_ready
    }

    pub(crate) fn recover_surface(
        &mut self,
        device: &lotus_windows::graphics::DeviceRecovery<'_>,
    ) -> Result<(), AppError> {
        self.presentation_ready = false;
        self.surface.value_mut().recover(device)?;
        Ok(())
    }
}
