use std::time::Instant;

use lotus_core::settings::{DockSettings, DockZone};
use lotus_dock::scene::DockPresenter;
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_ui::frame::{FramePass, ScheduledSurface};
use lotus_ui::geometry::NonZeroPhysicalSize;
use lotus_windows::WindowHandle;
use lotus_windows::graphics::{CompositionSurfaceState, DeviceState, GraphicsDevice};
use lotus_windows::responsiveness::{LayoutOperation, METRICS};
use lotus_windows::window::{DockWindow, PointerEvent, StatusEvent, StatusWindow};

use crate::app::AppError;
use crate::app::dock::{dock_anchor, metrics, status_items};
use crate::app::runtime::resize_surface;
use crate::app::status::ZoneAction;
use crate::app::surface_render::frame_outcome;
use crate::app::theme::theme_for;
use crate::app::visuals::{
    DockHitTarget, DockIcon, DockScene, MediaItem, SystemStatusItem, surface_size,
};

pub(super) struct StatusZone {
    window: StatusWindow,
    surface: Option<ScheduledSurface<CompositionSurfaceState>>,
    scene: DockScene,
    zone: Option<DockZone>,
    auto_hide_progress: f32,
    presenter: DockPresenter,
}

impl StatusZone {
    pub(super) fn new(
        window: StatusWindow,
        settings: &DockSettings,
    ) -> Result<Self, AppError> {
        Ok(Self {
            scene: build_scene(window.dpi(), DockZone::Center, settings, None, None)?,
            window,
            surface: None,
            zone: None,
            auto_hide_progress: 1.0,
            presenter: DockPresenter::default(),
        })
    }

    pub(super) fn status_owner(&self) -> Option<WindowHandle> {
        (self.zone.is_some() && !self.scene.status_items().is_empty())
            .then(|| self.window.handle())
    }

    pub(super) fn diagnostic_state(&self) -> (bool, bool, bool) {
        let surface = self.surface.as_ref();
        (
            surface.is_some_and(ScheduledSurface::is_dirty),
            surface.is_some_and(ScheduledSurface::is_animating),
            self.zone.is_some(),
        )
    }

    pub(super) fn sync(
        &mut self,
        dock: &DockWindow,
        zone: Option<DockZone>,
        settings: &DockSettings,
        media: Option<&MediaItem>,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let Some(zone) = zone else {
            if self.zone.take().is_some() {
                self.window.set_visible(false);
                self.surface = None;
                self.presenter = DockPresenter::default();
                self.scene.replace_media(None);
                self.scene.replace_status_items(Vec::new());
            }
            return Ok(());
        };

        // A dormant window may still live on the old primary display. Size and
        // observe the scene on the dock's display before moving the window.
        let mut scene = build_scene(
            dock.dpi(),
            zone,
            settings,
            media
                .filter(|_| settings.show_media_controls && settings.media_zone == zone)
                .cloned(),
            (settings.system_status_zone == zone)
                .then(|| status_items(settings, dock.handle())),
        )?;
        if self.zone == Some(zone) {
            scene.retain_interaction_from(&self.scene);
        }
        let size = scene.desired_size();
        let physical = NonZeroPhysicalSize::new(size.width(), size.height())
            .ok_or(AppError::ZeroSizedSurface)?;

        dock.place_status_window(&self.window, physical, zone, settings)?;
        self.window
            .set_auto_hide_progress(self.auto_hide_progress)?;
        lotus_windows::backdrop::apply_dock_settings(self.window.handle(), settings);

        if let Some(surface) = &mut self.surface {
            resize_surface(graphics, surface.value_mut(), surface_size(size))?;
        } else {
            let device = graphics.ready().ok_or(AppError::GraphicsUnavailable)?;
            self.surface = Some(ScheduledSurface::new(CompositionSurfaceState::create(
                device,
                self.window.handle(),
                surface_size(size),
            )?));
        }
        self.scene = scene;
        self.zone = Some(zone);
        if self.window.is_fullscreen_occluded() != dock.is_fullscreen_occluded() {
            self.set_fullscreen_occluded(dock.is_fullscreen_occluded())?;
        }
        self.window.set_visible(dock.is_visible());
        Ok(())
    }

    // Keep the HWND, backdrop and status readings intact for content-only
    // changes. Scene replacement also reconciles presses against the session.
    pub(super) fn update_media(
        &mut self,
        placement: Option<DockZone>,
        media_zone: DockZone,
        media: Option<&MediaItem>,
    ) -> bool {
        if self.zone != placement {
            return false;
        }
        if placement != Some(media_zone) {
            return true;
        }
        // Media width depends only on presence and metadata mode at a fixed DPI.
        if self.scene.media().map(|item| item.show_metadata)
            != media.map(|item| item.show_metadata)
        {
            return false;
        }
        self.scene.replace_media(media.cloned());
        self.invalidate();
        true
    }

    pub(super) fn set_visible(&self, dock_visible: bool) {
        self.window.set_visible(dock_visible && self.zone.is_some());
    }

    pub(super) fn set_auto_hidden(&self, hidden: bool) {
        self.window.set_auto_hidden(hidden);
        if !hidden {
            self.window.set_visible(self.zone.is_some());
        }
    }

    pub(super) fn set_auto_hide_progress(&mut self, progress: f32) -> Result<(), AppError> {
        // Remember the current slide even while the HWND has no content.
        self.auto_hide_progress = progress;
        if self.zone.is_some() {
            self.window.set_auto_hide_progress(progress)?;
        }
        Ok(())
    }

    pub(super) fn pointer_in_reveal_corridor(&self) -> Result<bool, AppError> {
        Ok(self.zone.is_some() && self.window.pointer_in_reveal_corridor()?)
    }

    pub(super) fn set_fullscreen_occluded(
        &mut self,
        occluded: bool,
    ) -> Result<(), AppError> {
        if self.zone.is_some() {
            self.window.set_fullscreen_occluded(occluded)?;
            if occluded && let Some(surface) = &mut self.surface {
                surface.stop_animation();
            }
        }
        Ok(())
    }

    pub(super) fn refresh(&mut self, settings: &DockSettings) {
        let Some(active) = self.zone else {
            return;
        };

        let next = if settings.system_status_zone == active {
            status_items(settings, self.window.handle())
        } else {
            Vec::new()
        };
        if self.scene.status_items() != next {
            self.scene.replace_status_items(next);
            self.invalidate();
        }
    }

    pub(super) fn drain_events_up_to(
        &mut self,
        limit: usize,
    ) -> impl Iterator<Item = StatusEvent> + '_ {
        self.window.drain_events_up_to(limit)
    }

    pub(super) fn has_pending_events(&self) -> bool {
        self.window.has_pending_events()
    }

    pub(super) fn handle_event(
        &mut self,
        event: StatusEvent,
        dock: &DockWindow,
        settings: &DockSettings,
        media: Option<&MediaItem>,
        graphics: &mut DeviceState,
    ) -> Result<Option<(ZoneAction, WindowHandle)>, AppError> {
        if self.zone.is_none() {
            return Ok(None);
        }
        let (action, scene_changed) = match event {
            StatusEvent::Pointer(pointer) => match pointer {
                PointerEvent::Moved { x, y } => {
                    let target = self.hit_test(x, y);
                    (None, self.scene.set_hovered(target))
                }
                PointerEvent::Left => (None, self.scene.set_hovered(None)),
                PointerEvent::LeftButtonPressed { x, y } => {
                    let target = self.hit_test(x, y);
                    (None, self.scene.set_pressed(target))
                }
                PointerEvent::LeftButtonReleased { x, y } => {
                    let target = self.hit_test(x, y);
                    let pressed = self.scene.interaction().pressed;
                    let changed = self.scene.set_pressed(None);
                    ((pressed == target).then_some(target).flatten(), changed)
                }
                PointerEvent::Cancelled => (None, self.scene.set_pressed(None)),
            },
            StatusEvent::DpiChanged { .. } => {
                self.sync(dock, self.zone, settings, media, graphics)?;
                return Ok(None);
            }
            // sync owns the surface size. A queued WM_SIZE can describe an
            // intermediate DPI suggestion from before the final placement.
            StatusEvent::Resized { .. } | StatusEvent::RenderRequested => (None, true),
        };
        if scene_changed {
            self.invalidate();
        }

        Ok(action
            .and_then(auxiliary_action)
            .map(|action| (action, self.window.handle())))
    }

    pub(super) fn render_frame(
        &mut self,
        pass: &mut FramePass,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let Some(surface) = &mut self.surface else {
            return Ok(());
        };

        let animation_allowed =
            self.window.is_visible() && !self.window.is_fullscreen_occluded();
        let size = self.scene.desired_size();
        let (presentation, animating) =
            self.presenter
                .present(&self.scene, size.width(), size.height());
        pass.render(surface, |surface| {
            frame_outcome(graphics, surface.render_scene(&presentation, animating))
                .map(|frame| frame.with_animation_allowed(animation_allowed))
        })
    }

    pub(super) fn invalidate(&mut self) {
        if let Some(surface) = &mut self.surface {
            surface.invalidate();
        }
    }

    pub(super) fn recover_surface(
        &mut self,
        device: &GraphicsDevice,
    ) -> Result<(), AppError> {
        if let Some(surface) = &mut self.surface {
            surface.value_mut().recover(device)?;
        }
        Ok(())
    }

    fn hit_test(&self, x: i32, y: i32) -> Option<DockHitTarget> {
        let x = u32::try_from(x).ok()?;
        let y = u32::try_from(y).ok()?;
        let size = self.scene.desired_size();
        let started = Instant::now();
        let target = self
            .scene
            .layout(size.width(), size.height())
            .hit_test(x, y);
        METRICS.record_layout(LayoutOperation::StatusHitTest, started.elapsed());
        target
    }
}

fn build_scene(
    dpi: u32,
    zone: DockZone,
    settings: &DockSettings,
    media: Option<MediaItem>,
    status: Option<Vec<SystemStatusItem>>,
) -> Result<DockScene, AppError> {
    let mut scene = DockScene::new(
        dpi,
        metrics(settings)?,
        DockIcon::Embedded(EmbeddedIcon::LotusPixel),
        Vec::new(),
    )
    .ok_or(AppError::InvalidScene)?;
    scene.set_anchor(dock_anchor(zone));
    scene.set_launcher_button_visible(false);
    scene.replace_media(media);
    scene.replace_status_items(status.unwrap_or_default());
    let _ = scene.set_theme(theme_for(settings));
    Ok(scene)
}

fn auxiliary_action(target: DockHitTarget) -> Option<ZoneAction> {
    match target {
        DockHitTarget::Media(target) => Some(ZoneAction::Media(target)),
        DockHitTarget::SystemStatus(kind) => Some(ZoneAction::Status(kind)),
        DockHitTarget::Item(_) | DockHitTarget::Jirachi | DockHitTarget::ShowDesktop => {
            None
        }
    }
}
