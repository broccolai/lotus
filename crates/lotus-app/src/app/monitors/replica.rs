use std::time::{Duration, Instant};

use lotus_core::settings::DockSettings;
use lotus_dock::scene::DockPresenter;
use lotus_ui::frame::{FramePass, ScheduledSurface};
use lotus_ui::geometry::NonZeroPhysicalSize;
use lotus_windows::graphics::{CompositionSurfaceState, DeviceState, GraphicsDevice};
use lotus_windows::responsiveness::{LayoutOperation, METRICS};
use lotus_windows::window::{
    DockContextRequest, DockEvent, DockReplicaWindow, DockWindow, PointerEvent,
    PopupAlignment, SignedPoint,
};

use crate::app::AppError;
use crate::app::monitors::DockAction;
use crate::app::runtime::{AutoHideFrame, AutoHideTransition, resize_surface};
use crate::app::surface_render::frame_outcome;
use crate::app::visuals::{DockAnchor, DockHitTarget, DockScene, surface_size};

pub(super) struct MonitorDock {
    hover: Option<lotus_windows::desktop::DragHover>,
    window: DockReplicaWindow,
    surface: ScheduledSurface<CompositionSurfaceState>,
    scene: DockScene,
    interaction_revision: u64,
    presenter: DockPresenter,
    auto_hide_engaged: bool,
    auto_hidden: bool,
    sliding: bool,
    deferred_display_refresh: bool,
    last_auto_hide_interaction: Instant,
    auto_hide_transition: AutoHideTransition,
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
            scene,
            interaction_revision,
            presenter: DockPresenter::default(),
            auto_hide_engaged: false,
            auto_hidden: false,
            sliding: false,
            deferred_display_refresh: false,
            last_auto_hide_interaction: Instant::now(),
            auto_hide_transition: AutoHideTransition::visible(),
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
        if !self.sliding {
            self.deferred_display_refresh = false;
        }
        Ok(())
    }

    pub(super) fn handle(&self) -> lotus_windows::WindowHandle {
        self.window.handle()
    }

    pub(super) fn dpi(&self) -> u32 {
        if self.sliding {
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
        !self.sliding && self.deferred_display_refresh
    }

    pub(super) fn dpi_changed(&self) -> bool {
        self.dpi() != self.scene.dpi()
    }

    fn set_slide_progress(&mut self, progress: f32) -> Result<(), AppError> {
        self.window.set_auto_hide_progress(progress)?;
        self.sliding = progress < 1.0;
        Ok(())
    }

    pub(super) fn sync_auto_hide(
        &mut self,
        enabled: bool,
        popup_open: bool,
        maximized: &lotus_windows::window_tracker::MaximizedDisplays,
    ) -> Result<bool, AppError> {
        let enabled = enabled || maximized.contains(&self.window);
        if !enabled || self.window.is_fullscreen_occluded() {
            if !self.auto_hide_engaged {
                return Ok(false);
            }
            let changed =
                self.auto_hide_transition.is_active() || (!enabled && self.auto_hidden);
            self.auto_hide_transition =
                AutoHideTransition::settled(!enabled || !self.auto_hidden);
            self.set_slide_progress(1.0)?;
            if !enabled {
                self.auto_hidden = false;
                self.window.set_auto_hidden(false);
                self.window.set_visible(true);
                self.auto_hide_engaged = false;
            }
            self.last_auto_hide_interaction = Instant::now();
            return Ok(changed);
        }
        self.auto_hide_engaged = true;
        let interacting = self.window.pointer_at_monitor_bottom_edge()?
            || (!self.auto_hidden && popup_open)
            || (!self.auto_hidden && self.window.pointer_in_reveal_corridor()?);
        if interacting {
            self.last_auto_hide_interaction = Instant::now();
            return self.set_auto_hide_visible(true);
        }
        if self.last_auto_hide_interaction.elapsed() >= Duration::from_millis(450) {
            return self.set_auto_hide_visible(false);
        }
        self.advance_auto_hide()
    }

    fn set_auto_hide_visible(&mut self, visible: bool) -> Result<bool, AppError> {
        if !self.auto_hide_transition.retarget(visible) {
            return self.advance_auto_hide();
        }
        if visible {
            self.set_slide_progress(self.auto_hide_transition.progress())?;
            self.auto_hidden = false;
            self.window.set_auto_hidden(false);
            self.window.set_visible(true);
            self.surface.invalidate();
            return Ok(true);
        }
        self.advance_auto_hide()
    }

    fn advance_auto_hide(&mut self) -> Result<bool, AppError> {
        if self.auto_hidden {
            return Ok(false);
        }
        match self.auto_hide_transition.frame() {
            AutoHideFrame::Sliding(progress) => {
                self.set_slide_progress(progress)?;
                return Ok(true);
            }
            AutoHideFrame::Visible => {
                self.set_slide_progress(1.0)?;
                return Ok(false);
            }
            AutoHideFrame::Hidden => self.window.set_auto_hidden(true),
        }
        self.set_slide_progress(1.0)?;
        self.auto_hidden = true;
        self.surface.stop_animation();
        Ok(true)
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
                        self.popup_target_anchor(*request)
                    {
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
        let (action, scene_changed) = match event {
            PointerEvent::Moved { x, y } => {
                let target = hit_test(&self.scene, x, y);
                (None, self.scene.set_hovered(target))
            }
            PointerEvent::Left => (None, self.scene.set_hovered(None)),
            PointerEvent::LeftButtonPressed { x, y } => {
                let target = hit_test(&self.scene, x, y);
                (None, self.scene.set_pressed(target))
            }
            PointerEvent::LeftButtonReleased { x, y } => {
                let target = hit_test(&self.scene, x, y);
                let pressed = self.scene.interaction().pressed;
                let changed = self.scene.set_pressed(None);
                let action = if pressed == target {
                    target.map(|target| DockAction::Activate {
                        interaction_revision: self.interaction_revision,
                        target,
                        owner: self.window.handle(),
                        anchor: self.window.client_to_screen(SignedPoint { x, y }).ok(),
                    })
                } else {
                    None
                };
                (action, changed)
            }
            PointerEvent::Cancelled => (None, self.scene.set_pressed(None)),
        };
        if scene_changed {
            self.surface.invalidate();
        }
        action
    }

    fn popup_target_anchor(
        &self,
        request: DockContextRequest,
    ) -> Option<(DockHitTarget, SignedPoint, PopupAlignment)> {
        let DockContextRequest::Pointer { screen, client, .. } = request else {
            return None;
        };
        let target = hit_test(&self.scene, client.x, client.y)?;
        let size = self.scene.desired_size();
        let started = Instant::now();
        let layout = self.scene.layout(size.width(), size.height());
        METRICS.record_layout(LayoutOperation::MonitorPopup, started.elapsed());
        let bounds = match target {
            DockHitTarget::Item(source_index) => layout
                .items
                .iter()
                .find(|item| item.source_index == source_index)
                .map(|item| item.bounds)?,
            DockHitTarget::Jirachi => layout.jirachi,
            DockHitTarget::Media(_)
            | DockHitTarget::SystemStatus(_)
            | DockHitTarget::ShowDesktop => return None,
        };
        let (anchor_x, alignment) = match (target, self.scene.anchor()) {
            (DockHitTarget::Jirachi, DockAnchor::Left) => (0, PopupAlignment::Start),
            (DockHitTarget::Jirachi, DockAnchor::Right) => {
                (size.width(), PopupAlignment::End)
            }
            _ => (
                bounds.left.saturating_add(bounds.width / 2),
                PopupAlignment::Center,
            ),
        };
        let anchor_x = i32::try_from(anchor_x).ok()?;
        Some((
            target,
            SignedPoint {
                x: screen.x.saturating_sub(client.x).saturating_add(anchor_x),
                y: self
                    .window
                    .handle()
                    .dock_popup_y(screen.y.saturating_sub(client.y), self.scene.dpi()),
            },
            alignment,
        ))
    }
}

fn hit_test(scene: &DockScene, x: i32, y: i32) -> Option<DockHitTarget> {
    let x = u32::try_from(x).ok()?;
    let y = u32::try_from(y).ok()?;
    let size = scene.desired_size();
    let started = Instant::now();
    let target = scene.layout(size.width(), size.height()).hit_test(x, y);
    METRICS.record_layout(LayoutOperation::MonitorHitTest, started.elapsed());
    target
}
