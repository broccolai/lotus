use std::time::Instant;

use lotus_core::settings::DockSettings;
use lotus_dock::auto_hide::{AutoHide, Reveal};
use lotus_dock::interaction::DockInteraction;
use lotus_dock::scene::DockPresenter;
use lotus_ui::frame::{FramePass, ScheduledSurface};
use lotus_ui::geometry::NonZeroPhysicalSize;
use lotus_windows::applications::window_tracker::FullscreenDisplay;
use lotus_windows::graphics::{CompositionSurfaceState, DeviceRecovery, DeviceState};
use lotus_windows::window::{DockEvent, DockReplicaWindow, DockWindow, backdrop};

use super::MonitorDockEventDrain;
use crate::error::AppError;
use crate::features::dock::DockRuntime;
use crate::features::dock::pointer::DockSource;
use crate::presentation::layout::resize_surface;
use crate::presentation::render::render_dock;
use crate::presentation::visuals::{DockScene, DockSize, surface_size};

pub(super) struct MonitorDock {
    hover: Option<lotus_windows::desktop::DragHover>,
    window: DockReplicaWindow,
    surface: ScheduledSurface<CompositionSurfaceState>,
    scene: DockScene,
    interaction: DockInteraction,
    interaction_revision: u64,
    presenter: DockPresenter,
    auto_hide: AutoHide,
    deferred_display_refresh: bool,
}

impl MonitorDock {
    pub(super) fn create(
        dock: &DockWindow,
        window: DockReplicaWindow,
        model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<Self, AppError> {
        let mut scene = model.replica_scene(window.handle(), window.dpi())?;
        let settings = model.settings();
        let interaction_revision = model.interaction_revision();
        let hover = lotus_windows::desktop::DragHover::register(window.handle());
        if let Some(target) = &hover {
            target.update(model.revision(), || model.hover_groups());
        }
        let size = scene.desired_size();
        let physical = NonZeroPhysicalSize::new(size.width(), size.height())
            .ok_or(AppError::ZeroSizedSurface)?;
        dock.place_secondary_dock_window(&window, physical, settings)?;
        model.mark_replica_display(&mut scene, window.handle());
        backdrop::apply_dock_settings(window.handle(), settings);
        let device = graphics.ready().ok_or(AppError::GraphicsUnavailable)?;
        let surface =
            CompositionSurfaceState::create(device, window.handle(), surface_size(size))?;
        let interaction = DockInteraction::new(window.surface().drag_threshold());
        Ok(Self {
            hover,
            window,
            surface: ScheduledSurface::new(surface),
            interaction,
            scene,
            interaction_revision,
            presenter: DockPresenter::default(),
            auto_hide: AutoHide::new(Instant::now()),
            deferred_display_refresh: false,
        })
    }

    pub(super) fn reposition(
        &mut self,
        dock: &DockWindow,
        settings: &DockSettings,
    ) -> Result<(), AppError> {
        self.place(dock, settings, self.scene.desired_size())
    }

    fn place(
        &mut self,
        dock: &DockWindow,
        settings: &DockSettings,
        size: DockSize,
    ) -> Result<(), AppError> {
        let physical = NonZeroPhysicalSize::new(size.width(), size.height())
            .ok_or(AppError::ZeroSizedSurface)?;
        dock.place_secondary_dock_window(&self.window, physical, settings)?;
        if !self.auto_hide.frame().sliding() {
            self.deferred_display_refresh = false;
        }
        Ok(())
    }

    pub(super) fn handle(&self) -> lotus_windows::WindowHandle {
        self.window.handle()
    }

    fn dpi(&self) -> u32 {
        if self.auto_hide.frame().sliding() {
            self.scene.dpi()
        } else {
            self.window.dpi()
        }
    }

    pub(super) fn has_pending_events(&self) -> bool {
        self.window.has_pending_events()
    }

    pub(super) fn is_visible(&self) -> bool {
        self.window.surface().can_animate()
    }

    pub(super) fn diagnostic_surface_state(&self) -> (bool, bool, bool) {
        (
            self.surface.is_dirty(),
            self.surface.is_animating(),
            self.window.is_visible(),
        )
    }

    pub(super) fn sync_visibility(
        &mut self,
        fullscreen: Option<FullscreenDisplay>,
    ) -> Result<(), AppError> {
        let occluded = fullscreen.is_some_and(|display| display.contains(&self.window));
        if self.window.set_fullscreen_occluded(occluded)? {
            self.interaction.cancel(&mut self.scene);
            self.window.discard_pending_input();
            self.invalidate();
        }
        if occluded {
            self.surface.stop_animation();
        }
        Ok(())
    }

    pub(super) fn display_refresh_pending(&self) -> bool {
        !self.auto_hide.frame().sliding() && self.deferred_display_refresh
    }

    pub(super) fn dpi_changed(&self) -> bool {
        self.dpi() != self.scene.dpi()
    }

    pub(super) fn sync_auto_hide(
        &mut self,
        tick: &crate::features::dock::auto_hide::AutoHideTick<'_>,
    ) -> Result<bool, AppError> {
        let previous = self.auto_hide.frame();
        let frame = tick.update(
            &mut self.auto_hide,
            self.window.surface(),
            tick.maximized.contains(&self.window),
            self.scene.drag().is_some(),
            |_| false,
        )?;
        if frame == Some(Reveal::Hidden) {
            self.surface.stop_animation();
        } else if previous == Reveal::Hidden && frame.is_some() {
            self.surface.invalidate();
        }
        Ok(frame.is_some())
    }

    pub(super) fn refresh(
        &mut self,
        dock: &DockWindow,
        model: &DockRuntime,
        graphics: &mut DeviceState,
        reposition: bool,
    ) -> Result<(), AppError> {
        let mut scene = model.replica_scene(self.handle(), self.dpi())?;
        let settings = model.settings();
        let interaction_revision = model.interaction_revision();
        let interaction_changed = self.interaction_revision != interaction_revision;
        if interaction_changed {
            // A bounded drain may leave raw input queued against the old scene.
            self.window.discard_pending_input();
        } else {
            scene.retain_interaction_from(&self.scene);
        }
        let size = scene.desired_size();
        let size_changed = self.scene.desired_size() != size;
        if reposition || size_changed || self.scene.dpi() != scene.dpi() {
            self.place(dock, settings, size)?;
        }
        if size_changed {
            resize_surface(graphics, self.surface.value_mut(), surface_size(size))?;
        }
        model.mark_replica_display(&mut scene, self.handle());
        if let Some(target) = &self.hover {
            target.update(model.revision(), || model.hover_groups());
        }
        if scene.interaction().pressed.is_none() {
            self.interaction.release();
        }
        if self.scene.dpi() != scene.dpi() {
            self.interaction
                .set_drag_threshold(self.window.surface().drag_threshold());
        }
        self.scene = scene;
        self.interaction_revision = interaction_revision;
        self.surface.invalidate();
        Ok(())
    }

    pub(super) fn update_activity(
        &mut self,
        group: &impl Fn(usize) -> lotus_dock::activity::Activity,
    ) {
        self.scene.update_activity(group);
        self.invalidate();
    }

    pub(super) fn invalidate(&mut self) {
        self.surface.invalidate();
    }

    pub(super) fn recover_surface(
        &mut self,
        device: &DeviceRecovery<'_>,
    ) -> Result<(), AppError> {
        self.surface.value_mut().recover(device)?;
        Ok(())
    }

    pub(super) fn drain_events_up_to(
        &mut self,
        graphics: &mut DeviceState,
        limit: usize,
        drain: &mut MonitorDockEventDrain,
    ) -> Result<(), AppError> {
        let events = self.window.drain_events_up_to(limit).collect::<Vec<_>>();
        drain.drained_events += events.len();
        let actions = &mut drain.actions;
        let first_action = actions.len();
        for event in &events {
            match event {
                DockEvent::Wheel { .. }
                | DockEvent::Pointer(_)
                | DockEvent::ContextMenuRequested(_) => {
                    if self.deferred_display_refresh {
                        continue;
                    }
                    let (changed, action) = DockSource::Replica.resolve(
                        *event,
                        &mut self.scene,
                        &mut self.interaction,
                        self.window.surface(),
                        self.interaction_revision,
                    );
                    if changed {
                        self.surface.invalidate();
                    }
                    actions.extend(action);
                }
                DockEvent::DpiChanged { .. } => {
                    // Windows applied a suggested rectangle. Even a round trip
                    // back to the original DPI needs its resting bounds restored.
                    self.deferred_display_refresh = true;
                    actions.truncate(first_action);
                    self.window.discard_pending_input();
                    if self.interaction.cancel(&mut self.scene) {
                        self.invalidate();
                    }
                }
                DockEvent::Resized { width, height } => {
                    // Ignore intermediate DPI suggestions queued before placement.
                    let size = self.scene.desired_size();
                    if (*width, *height) == (size.width(), size.height()) {
                        resize_surface(
                            graphics,
                            self.surface.value_mut(),
                            surface_size(size),
                        )?;
                    }
                }
                DockEvent::RenderRequested => self.surface.invalidate(),
                DockEvent::AnimationFrame
                | DockEvent::MascotAnimationDeadline
                | DockEvent::StatusRefreshRequested => {}
            }
        }
        Ok(())
    }

    pub(super) fn render_frame(&mut self, pass: &mut FramePass) -> Result<(), AppError> {
        render_dock(
            pass,
            self.window.surface(),
            &mut self.surface,
            &mut self.presenter,
            &self.scene,
            self.hover.as_ref(),
        )
    }
}
