use std::time::Instant;

use lotus_core::settings::DockSettings;
use lotus_dock::auto_hide::{AutoHide, Reveal};
use lotus_dock::interaction::{DockInteraction, DockInteractionIntent};
use lotus_dock::scene::DockPresenter;
use lotus_ui::frame::{FramePass, ScheduledSurface};
use lotus_ui::geometry::NonZeroPhysicalSize;
use lotus_windows::graphics::{CompositionSurfaceState, DeviceState, GraphicsDevice};
use lotus_windows::responsiveness::LayoutOperation;
use lotus_windows::window::{
    DockEvent, DockReplicaWindow, DockWindow, PointerEvent, SignedPoint,
};

use crate::app::AppError;
use crate::app::monitors::DockAction;
use crate::app::runtime::resize_surface;
use crate::app::surface_render::frame_outcome;
use crate::app::visuals::{DockScene, surface_size};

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

pub(super) struct ReplicaEventDrain {
    pub(super) actions: Vec<DockAction>,
    pub(super) drained_events: usize,
    pub(super) topology_refresh_requested: bool,
}

impl MonitorDock {
    pub(super) fn create(
        dock: &DockWindow,
        window: DockReplicaWindow,
        input: super::MonitorReplicaInput,
        settings: &DockSettings,
        graphics: &mut DeviceState,
    ) -> Result<Self, AppError> {
        let super::MonitorReplicaInput {
            scene,
            interaction_revision,
            slots,
            ..
        } = input;
        let hover = lotus_windows::desktop::DragHover::register(window.handle());
        if let Some(target) = &hover {
            target.update(slots);
        }
        let size = scene.desired_size();
        let physical = NonZeroPhysicalSize::new(size.width(), size.height())
            .ok_or(AppError::ZeroSizedSurface)?;
        dock.place_secondary_dock_window(&window, physical, settings)?;
        lotus_windows::backdrop::apply_dock_settings(window.handle(), settings);
        let device = graphics.ready().ok_or(AppError::GraphicsUnavailable)?;
        let surface =
            CompositionSurfaceState::create(device, window.handle(), surface_size(size))?;
        Ok(Self {
            hover,
            window,
            surface: ScheduledSurface::new(surface),
            interaction: DockInteraction::new(replica_threshold(dock, scene.dpi())),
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
        let size = self.scene.desired_size();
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

    pub(super) fn dpi(&self) -> u32 {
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
        self.window.is_visible() && !self.window.is_fullscreen_occluded()
    }

    pub(super) fn diagnostic_surface_state(&self) -> (bool, bool) {
        (self.surface.is_dirty(), self.surface.is_animating())
    }

    pub(super) fn sync_visibility(
        &mut self,
        fullscreen: Option<lotus_windows::window_tracker::FullscreenDisplay>,
    ) -> Result<(), AppError> {
        let occluded = fullscreen.is_some_and(|display| display.contains(&self.window));
        self.window.set_fullscreen_occluded(occluded)?;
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
        tick: &crate::app::auto_hide::AutoHideTick<'_>,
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
        input: super::MonitorReplicaInput,
        settings: &DockSettings,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let super::MonitorReplicaInput {
            mut scene,
            interaction_revision,
            slots,
            ..
        } = input;
        let interaction_changed = self.interaction_revision != interaction_revision;
        if !interaction_changed {
            scene.retain_interaction_from(&self.scene);
        }
        let size = scene.desired_size();
        if interaction_changed
            || self.scene.desired_size() != size
            || self.scene.dpi() != scene.dpi()
        {
            let physical = NonZeroPhysicalSize::new(size.width(), size.height())
                .ok_or(AppError::ZeroSizedSurface)?;
            dock.place_secondary_dock_window(&self.window, physical, settings)?;
            resize_surface(graphics, self.surface.value_mut(), surface_size(size))?;
        }
        if interaction_changed {
            lotus_windows::backdrop::apply_dock_settings(self.window.handle(), settings);
        }
        if let Some(target) = &self.hover {
            target.update(slots);
        }
        if scene.interaction().pressed.is_none() {
            self.interaction.release();
        }
        if self.scene.dpi() != scene.dpi() {
            self.interaction
                .set_drag_threshold(replica_threshold(dock, scene.dpi()));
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
        device: &GraphicsDevice,
    ) -> Result<(), AppError> {
        self.surface.value_mut().recover(device)?;
        Ok(())
    }

    pub(super) fn drain_events_up_to(
        &mut self,
        graphics: &mut DeviceState,
        limit: usize,
    ) -> Result<ReplicaEventDrain, AppError> {
        let events = self.window.drain_events_up_to(limit).collect::<Vec<_>>();
        let mut actions = Vec::new();
        let mut topology_refresh_requested = false;
        for event in &events {
            match event {
                DockEvent::Pointer(pointer) => {
                    if let Some(action) = self.handle_pointer(*pointer) {
                        actions.push(action);
                    }
                }
                DockEvent::ContextMenuRequested(request) => {
                    if let Some((target, anchor, alignment)) =
                        crate::app::dock::pointer::popup_target_anchor(
                            &self.scene,
                            self.window.handle(),
                            *request,
                            LayoutOperation::MonitorPopup,
                        )
                    {
                        if self.interaction.cancel(&mut self.scene) {
                            self.surface.invalidate();
                        }
                        actions.push(DockAction::Context {
                            interaction_revision: self.interaction_revision,
                            target,
                            anchor,
                            alignment,
                            shift_held: request.shift_held(),
                        });
                    }
                }
                DockEvent::DpiChanged { .. } => {
                    // Windows applied a suggested rectangle. Even a round trip
                    // back to the original DPI needs its resting bounds restored.
                    self.deferred_display_refresh = true;
                }
                DockEvent::PlacementRefreshRequested => {
                    topology_refresh_requested = true;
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
        Ok(ReplicaEventDrain {
            drained_events: events.len(),
            actions,
            topology_refresh_requested,
        })
    }

    pub(super) fn render_frame(
        &mut self,
        pass: &mut FramePass,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let animation_allowed =
            self.window.is_visible() && !self.window.is_fullscreen_occluded();
        let size = self.scene.desired_size();
        let (presentation, animating) =
            self.presenter
                .present(&self.scene, size.width(), size.height());
        pass.render(&mut self.surface, |surface| {
            frame_outcome(graphics, surface.render_scene(&presentation, animating))
                .map(|frame| frame.with_animation_allowed(animation_allowed))
        })
    }

    fn handle_pointer(&mut self, event: PointerEvent) -> Option<DockAction> {
        let outcome = crate::app::dock::pointer::dock_event(
            &mut self.scene,
            &mut self.interaction,
            event,
            LayoutOperation::MonitorHitTest,
        );
        if outcome.changed {
            self.surface.invalidate();
        }
        let interaction_revision = self.interaction_revision;
        match outcome.intent? {
            DockInteractionIntent::Reorder(movement) => Some(DockAction::Reorder {
                interaction_revision,
                movement,
            }),
            DockInteractionIntent::Activate(target) => {
                let PointerEvent::LeftButtonReleased { x, y } = event else {
                    return None;
                };
                Some(DockAction::Activate {
                    interaction_revision,
                    target,
                    owner: self.window.handle(),
                    anchor: self.window.client_to_screen(SignedPoint { x, y }).ok(),
                })
            }
        }
    }
}

fn replica_threshold(dock: &DockWindow, dpi: u32) -> (u32, u32) {
    let (x, y) = dock.drag_threshold();
    let primary = u64::from(dock.dpi().max(1));
    let scale = |value: u32| {
        u32::try_from((u64::from(value) * u64::from(dpi) + primary / 2) / primary)
            .unwrap_or(u32::MAX)
    };
    (scale(x), scale(y))
}
