mod resize;

use std::time::Instant;

use lotus_core::settings::DockSettings;
use lotus_dock::popup::PopupSymbol;
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_ui::frame::{FrameOutcome, FramePass, ScheduledSurface};
use lotus_ui::geometry::NonZeroPhysicalSize;
use lotus_windows::graphics::context_menu_surface::ContextMenuCompositionSurfaceState;
use lotus_windows::graphics::surface::HiddenSurfaceTrim;
use lotus_windows::graphics::{DeviceRecovery, DeviceState};
use lotus_windows::window::dwm_thumbnail::DwmThumbnailHost;
use lotus_windows::window::{
    ContextMenuEvent, ContextMenuWindow, DismissRequest, PopupAlignment, SignedPoint,
    backdrop,
};
use resize::PopupLayout;

use crate::error::AppError;
use crate::presentation::render::frame_outcome;
use crate::presentation::visuals::ContextMenuScene;

pub(super) struct ContextMenuSurface {
    window: ContextMenuWindow,
    surface: Option<ScheduledSurface<ContextMenuCompositionSurfaceState>>,
    pub(super) thumbnails: DwmThumbnailHost,
    trim: HiddenSurfaceTrim,
    layout: Option<PopupLayout>,
}

impl super::ContextMenuRuntime {
    pub(crate) fn surface_trim_deadline(&self) -> Option<Instant> {
        self.surface.trim.deadline()
    }
}

impl ContextMenuSurface {
    pub(super) fn new(window: ContextMenuWindow) -> Self {
        Self {
            thumbnails: DwmThumbnailHost::new(window.handle()),
            window,
            surface: None,
            trim: HiddenSurfaceTrim::new(),
            layout: None,
        }
    }

    pub(super) fn handle(&self) -> lotus_windows::WindowHandle {
        self.window.handle()
    }

    pub(super) fn dpi(&self) -> u32 {
        self.window.dpi()
    }

    pub(super) fn diagnostic_state(&self) -> (bool, bool) {
        let surface = self.surface.as_ref();
        (
            surface.is_some_and(ScheduledSurface::is_dirty),
            surface.is_some_and(ScheduledSurface::is_animating),
        )
    }

    pub(super) fn prepare(
        &mut self,
        anchor: SignedPoint,
        alignment: PopupAlignment,
        scene: &mut ContextMenuScene,
        graphics: &mut DeviceState,
        preserve_input: bool,
    ) -> Result<(), AppError> {
        if self.surface.is_none() && graphics.ready().is_none() {
            return Err(AppError::GraphicsUnavailable);
        }

        let mut layout = None;
        let desired =
            self.window
                .prepare_at(anchor, alignment, preserve_input, |dpi, area| {
                    let next = PopupLayout::prepare(
                        self.layout,
                        anchor,
                        alignment,
                        scene,
                        dpi,
                        area,
                    );
                    layout = Some(next);
                    next.current
                })?;

        if let Some(surface) = &mut self.surface {
            surface.value_mut().resize(desired)?;
        } else {
            let device = graphics.ready().ok_or(AppError::GraphicsUnavailable)?;
            self.surface = Some(ScheduledSurface::new(
                ContextMenuCompositionSurfaceState::create(device, self.handle(), desired)?,
            ));
        }
        self.layout = layout;
        scene.set_viewport(desired);
        Ok(())
    }

    pub(super) fn pointer_pressed(&self) -> bool {
        self.window.pointer_pressed()
    }

    pub(super) fn finish_resize(
        &mut self,
        scene: &mut ContextMenuScene,
    ) -> Result<(), AppError> {
        if let Some(layout) = &mut self.layout
            && layout.resizing()
            && !self.window.pointer_pressed()
        {
            layout.finish();
            layout.advance(Instant::now(), &mut self.window, scene)?;
            let size = layout.current;
            self.resize_to_scene(size)?;
        }
        Ok(())
    }

    pub(super) fn resizing(&self) -> bool {
        self.layout.is_some_and(PopupLayout::resizing)
    }

    pub(super) fn show(&mut self) {
        self.trim.cancel();
        self.window.show();
    }

    pub(super) fn hide(&mut self) {
        self.layout = None;
        self.window.hide();
        self.thumbnails.clear();
        if let Some(surface) = &self.surface {
            self.trim.schedule(surface.value().size(), Instant::now());
        }
        self.stop_animation();
    }

    pub(super) fn apply_settings(&self, settings: &DockSettings) {
        backdrop::apply_context_menu_settings(self.handle(), settings);
    }

    pub(super) fn invalidate(&mut self) {
        if let Some(surface) = &mut self.surface {
            surface.invalidate();
        }
    }

    fn stop_animation(&mut self) {
        if let Some(surface) = &mut self.surface {
            surface.stop_animation();
        }
    }

    pub(super) fn discard(&mut self) {
        self.trim.cancel();
        self.layout = None;
        self.surface = None;
    }

    pub(super) fn recover(&mut self, device: &DeviceRecovery<'_>) -> Result<(), AppError> {
        if let Some(surface) = &mut self.surface {
            surface.value_mut().recover(device)?;
        }
        Ok(())
    }

    pub(super) fn render_frame(
        &mut self,
        pass: &mut FramePass,
        scene: &mut ContextMenuScene,
        visible: bool,
    ) -> Result<(), AppError> {
        if self.trim.take_due(pass.sampled_at(), visible) {
            self.discard();
        }
        if !visible {
            self.stop_animation();
            return Ok(());
        }

        self.window
            .update_tray_tips(scene.dpi(), scene.tray_view(), || {
                scene
                    .entries()
                    .into_iter()
                    .map(|entry| (entry.bounds, entry.label))
            });
        let surface = self
            .surface
            .as_mut()
            .ok_or(AppError::InvalidContextMenuScene)?;
        let now = pass.sampled_at();
        pass.render(surface, |surface| {
            let mut animate = false;
            if let Some(layout) = &mut self.layout
                && layout.resizing()
                && !self.window.pointer_pressed()
            {
                if !self.window.has_pending_events() {
                    layout.advance(now, &mut self.window, scene)?;
                    if surface.size() != layout.current.into() {
                        surface.resize(layout.current)?;
                    }
                }
                animate = layout.resizing();
            }
            let presentation = scene.presentation(popup_asset);
            match frame_outcome(surface.render_scene(&presentation))? {
                FrameOutcome::Complete { .. } => {
                    self.thumbnails.reconcile(&scene.picker_previews());
                    Ok(FrameOutcome::complete(animate))
                }
                FrameOutcome::Retry => {
                    self.thumbnails.clear();
                    Ok(FrameOutcome::Retry)
                }
            }
        })
    }

    pub(super) fn resize(&mut self, width: u32, height: u32) -> Result<(), AppError> {
        let Some(size) = NonZeroPhysicalSize::new(width, height) else {
            return Ok(());
        };
        self.resize_to_scene(size)
    }

    pub(super) fn resize_to_scene(
        &mut self,
        size: NonZeroPhysicalSize,
    ) -> Result<(), AppError> {
        if let Some(surface) = &mut self.surface {
            surface.value_mut().resize(size)?;
        }
        Ok(())
    }

    pub(super) fn drain_events_up_to(
        &self,
        limit: usize,
    ) -> lotus_windows::window::InteractionEvents<ContextMenuEvent> {
        self.window.drain_events_up_to(limit)
    }

    pub(super) fn has_pending_events(&self) -> bool {
        self.window.has_pending_events()
    }

    pub(super) fn accepts_dismiss(&self, request: DismissRequest) -> bool {
        self.window.accepts_dismiss(request)
    }
}

const fn popup_asset(symbol: PopupSymbol) -> EmbeddedIcon {
    match symbol {
        PopupSymbol::Power => EmbeddedIcon::Power,
        PopupSymbol::Lock => EmbeddedIcon::Lock,
        PopupSymbol::Restart => EmbeddedIcon::Restart,
        PopupSymbol::Settings => EmbeddedIcon::Settings,
        PopupSymbol::Quit => EmbeddedIcon::SignOut,
        PopupSymbol::Close => EmbeddedIcon::Dismiss,
        PopupSymbol::Volume => EmbeddedIcon::Volume,
        PopupSymbol::Muted => EmbeddedIcon::Muted,
        PopupSymbol::Mixer => EmbeddedIcon::Mixer,
        PopupSymbol::Open => EmbeddedIcon::Open,
        PopupSymbol::Image => EmbeddedIcon::Image,
        PopupSymbol::Pin => EmbeddedIcon::Pin,
        PopupSymbol::Unpin => EmbeddedIcon::PinOff,
        PopupSymbol::Previous => EmbeddedIcon::ChevronLeft,
        PopupSymbol::Next => EmbeddedIcon::ChevronRight,
    }
}
