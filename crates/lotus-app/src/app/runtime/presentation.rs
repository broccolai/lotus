use std::time::{Duration, Instant};

use lotus_windows::graphics::{DeviceState, SurfaceError, SurfaceSize};
use lotus_windows::window_tracker::{FullscreenDisplay, WindowTracker};

use crate::app::modules::ModuleHost;
use crate::app::primary_dock::PrimaryDock;
use crate::app::{AppError, DockRuntime, Session};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct MonitorPresentationKey {
    tracker: u64,
    dock: u64,
    topology: u64,
    launcher_visible: bool,
}

pub(super) struct AutoHideDock {
    engaged: bool,
    hidden: bool,
    last_interaction: Instant,
    transition: AutoHideTransition,
}

#[derive(Clone, Copy)]
pub(crate) struct AutoHideTransition {
    from: f32,
    target: f32,
    started: Instant,
}

impl AutoHideTransition {
    const DURATION: Duration = Duration::from_millis(200);

    pub(crate) fn visible() -> Self {
        Self::settled(true)
    }

    pub(crate) fn settled(visible: bool) -> Self {
        Self {
            from: f32::from(visible),
            target: f32::from(visible),
            started: Instant::now(),
        }
    }

    pub(crate) fn retarget(&mut self, visible: bool) -> bool {
        let target = f32::from(visible);
        if (self.target - target).abs() < f32::EPSILON {
            return false;
        }
        let current = self.progress();
        self.from = current;
        self.target = target;
        self.started = Instant::now();
        true
    }

    pub(crate) fn progress(&self) -> f32 {
        let distance = (self.target - self.from).abs();
        if distance < f32::EPSILON {
            return self.target;
        }
        let duration = Self::DURATION.mul_f32(distance);
        let fraction =
            (self.started.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0);
        let eased = 1.0 - (1.0 - fraction).powi(3);
        self.from + (self.target - self.from) * eased
    }

    /// Sample once so a frame crossing the deadline cannot strand an HWND
    /// mid-slide. A hidden window must be parked on its own display.
    pub(crate) fn frame(&self) -> AutoHideFrame {
        let progress = self.progress();
        if (progress - self.target).abs() >= f32::EPSILON {
            AutoHideFrame::Sliding(progress)
        } else if self.target > 0.0 {
            AutoHideFrame::Visible
        } else {
            AutoHideFrame::Hidden
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        matches!(self.frame(), AutoHideFrame::Sliding(_))
    }
}

pub(crate) enum AutoHideFrame {
    Sliding(f32),
    Visible,
    Hidden,
}

impl AutoHideDock {
    pub(super) fn new() -> Self {
        Self {
            engaged: false,
            hidden: false,
            last_interaction: Instant::now(),
            transition: AutoHideTransition::visible(),
        }
    }

    pub(super) fn sync(
        &mut self,
        primary_dock: &mut PrimaryDock,
        model: &DockRuntime,
        auxiliary: &mut ModuleHost,
        enabled: bool,
    ) -> Result<bool, AppError> {
        if !enabled || primary_dock.window().is_fullscreen_occluded() {
            if !self.engaged {
                return Ok(false);
            }
            let changed = self.transition.is_active() || (!enabled && self.hidden);
            self.transition = AutoHideTransition::settled(!enabled || !self.hidden);
            primary_dock.window().set_auto_hide_progress(1.0)?;
            auxiliary.set_status_auto_hide_progress(1.0)?;
            if !enabled {
                self.hidden = false;
                primary_dock.window().set_auto_hidden(false);
                primary_dock.window().set_visible(true);
                auxiliary.set_status_auto_hidden(false);
                self.engaged = false;
            }
            self.last_interaction = Instant::now();
            return Ok(changed);
        }

        self.engaged = true;
        let at_edge = primary_dock.window().pointer_at_monitor_bottom_edge()?;
        let interacting = at_edge
            || (!self.hidden && primary_dock.window().pointer_in_reveal_corridor()?)
            || (!self.hidden && auxiliary.pointer_in_status_reveal_corridor()?)
            || model.scene().drag().is_some()
            || auxiliary.launcher_is_visible()
            || (!self.hidden && auxiliary.context_menu_is_visible());
        if interacting {
            self.last_interaction = Instant::now();
            return self.set_visible(primary_dock, auxiliary, true);
        }
        if self.last_interaction.elapsed() >= Duration::from_millis(450) {
            return self.set_visible(primary_dock, auxiliary, false);
        }
        self.advance(primary_dock, auxiliary)
    }

    fn set_visible(
        &mut self,
        primary_dock: &mut PrimaryDock,
        auxiliary: &mut ModuleHost,
        visible: bool,
    ) -> Result<bool, AppError> {
        if !self.transition.retarget(visible) {
            return self.advance(primary_dock, auxiliary);
        }
        if visible {
            self.hidden = false;
            primary_dock
                .window()
                .set_auto_hide_progress(self.transition.progress())?;
            auxiliary.set_status_auto_hide_progress(self.transition.progress())?;
            primary_dock.window().set_auto_hidden(false);
            primary_dock.window().set_visible(true);
            auxiliary.set_status_auto_hidden(false);
            primary_dock.invalidate();
            return Ok(true);
        }
        self.advance(primary_dock, auxiliary)
    }

    fn advance(
        &mut self,
        primary_dock: &mut PrimaryDock,
        auxiliary: &mut ModuleHost,
    ) -> Result<bool, AppError> {
        if self.hidden {
            return Ok(false);
        }
        let frame = self.transition.frame();
        let progress = match frame {
            AutoHideFrame::Sliding(progress) => progress,
            AutoHideFrame::Visible => 1.0,
            AutoHideFrame::Hidden => {
                primary_dock.window().set_auto_hidden(true);
                auxiliary.set_status_auto_hidden(true);
                1.0
            }
        };
        primary_dock.window().set_auto_hide_progress(progress)?;
        auxiliary.set_status_auto_hide_progress(progress)?;
        if !matches!(frame, AutoHideFrame::Hidden) {
            return Ok(matches!(frame, AutoHideFrame::Sliding(_)));
        }
        self.hidden = true;
        primary_dock.stop_animation();
        Ok(true)
    }
}

pub(super) fn monitor_presentation_key(
    window_tracker: &WindowTracker,
    dock_model: &DockRuntime,
    auxiliary: &ModuleHost,
) -> MonitorPresentationKey {
    MonitorPresentationKey {
        tracker: window_tracker.presentation_revision(),
        dock: dock_model.revision(),
        topology: auxiliary.monitor_topology_generation(),
        launcher_visible: auxiliary.launcher_is_visible(),
    }
}

pub(super) fn sync_monitor_presentation(
    session: Session,
    primary_dock: &mut PrimaryDock,
    graphics: &mut DeviceState,
    window_tracker: &WindowTracker,
    dock_model: &mut DockRuntime,
    auxiliary: &mut ModuleHost,
) -> Result<(), AppError> {
    if session == Session::Setup {
        primary_dock
            .window()
            .set_mascot_animation_deadline(dock_model.mascot_animation_deadline(false))?;
        return Ok(());
    }
    auxiliary.sync_monitor_docks(
        primary_dock.window(),
        dock_model,
        graphics,
        window_tracker,
    )?;
    if !session.integrates_shell() {
        let _changed = primary_dock.window().set_fullscreen_occluded(false)?;
        auxiliary.set_status_fullscreen_occluded(false)?;
        primary_dock.window().set_mascot_animation_deadline(
            dock_model.mascot_animation_deadline(primary_dock.window().is_visible()),
        )?;
        return Ok(());
    }
    apply_fullscreen_visibility(primary_dock, window_tracker, dock_model, auxiliary)?;
    let mascot_visible = (primary_dock.window().is_visible()
        && !primary_dock.window().is_fullscreen_occluded())
        || auxiliary.has_visible_monitor_dock();
    primary_dock.window().set_mascot_animation_deadline(
        dock_model.mascot_animation_deadline(mascot_visible),
    )?;
    Ok(())
}

pub(crate) fn apply_fullscreen_visibility(
    primary_dock: &mut PrimaryDock,
    tracker: &WindowTracker,
    model: &DockRuntime,
    auxiliary: &mut ModuleHost,
) -> Result<(), AppError> {
    let fullscreen_present = tracker
        .fullscreen_display()
        .is_some_and(FullscreenDisplay::primary);
    let temporarily_revealed = auxiliary.launcher_is_visible();
    let occluded = !dock_visible(
        model.settings().hide_when_fullscreen,
        fullscreen_present && !temporarily_revealed,
    );
    if occluded {
        auxiliary.hide_launcher();
        primary_dock.stop_animation();
    }
    let changed = primary_dock.window().set_fullscreen_occluded(occluded)?;
    if changed {
        lotus_windows::diagnostics::record_state(
            "dock.visibility",
            &[
                ("occluded", u64::from(occluded)),
                ("fullscreen_present", u64::from(fullscreen_present)),
                ("search_reveal", u64::from(temporarily_revealed)),
                (
                    "dock_visible",
                    u64::from(primary_dock.window().is_visible()),
                ),
            ],
        );
    }
    auxiliary.set_status_fullscreen_occluded(occluded)?;
    Ok(())
}

const fn dock_visible(hide_when_fullscreen: bool, fullscreen_present: bool) -> bool {
    !hide_when_fullscreen || !fullscreen_present
}

pub(crate) fn resize_surface(
    graphics: &mut DeviceState,
    surface: &mut lotus_windows::graphics::CompositionSurfaceState,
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

pub(crate) fn present_dock_change(
    primary_dock: &mut PrimaryDock,
    graphics: &mut DeviceState,
    host: &mut ModuleHost,
    model: &mut DockRuntime,
) -> Result<(), AppError> {
    primary_dock.resize_for_model(graphics, model)?;
    host.sync_status(primary_dock.window(), model, graphics)?;
    primary_dock.invalidate();
    Ok(())
}
