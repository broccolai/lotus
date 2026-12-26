pub(crate) mod placement;
mod replica;
mod sync;

use lotus_core::settings::{DockSettings, SettingsChanges};
use lotus_ui::frame::FramePass;
use lotus_windows::applications::window_tracker::WindowTracker;
use lotus_windows::graphics::{DeviceRecovery, DeviceState, SurfaceError};
use lotus_windows::window::{DockWindow, backdrop};

use self::replica::MonitorDock;
use crate::error::AppError;
use crate::features::dock::DockRuntime;
use crate::features::dock::pointer::DockAction;

#[derive(Default)]
pub(crate) struct MonitorDockEventDrain {
    pub(crate) actions: Vec<DockAction>,
    pub(crate) drained_events: usize,
}

pub(crate) struct MonitorDocks {
    fullscreen_occlusion_allowed: bool,
    docks: Vec<MonitorDock>,
    rendered_revision: u64,
    reservation_revision: u64,
    placement_dirty: bool,
    topology_dirty: bool,
    topology_generation: u64,
    health: MonitorIntegrationHealth,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MonitorIntegrationHealth {
    Disabled,
    Healthy,
    Degraded,
}

impl MonitorIntegrationHealth {
    fn isolate<T>(
        &mut self,
        operation: &'static str,
        result: Result<T, AppError>,
    ) -> Result<Option<T>, AppError> {
        match result {
            Ok(value) => Ok(Some(value)),
            Err(
                error @ (AppError::Surface(SurfaceError::DeviceLost(_))
                | AppError::GraphicsUnavailable
                | AppError::Graphics(_)),
            ) => Err(error),
            Err(error) => {
                *self = Self::Degraded;
                lotus_windows::diagnostics::record_error(operation, &error);
                Ok(None)
            }
        }
    }
}

impl MonitorDocks {
    // Retire only the failing HWND. A shared device failure interrupts the pass
    // and leaves the replicas available for the graphics recovery transaction.
    fn visit(
        &mut self,
        operation: &'static str,
        mut update: impl FnMut(&mut MonitorDock) -> Result<(), AppError>,
    ) -> Result<(), AppError> {
        let mut index = 0;
        while index < self.docks.len() {
            if self
                .health
                .isolate(operation, update(&mut self.docks[index]))?
                .is_some()
            {
                index += 1;
            } else {
                self.docks.remove(index);
            }
        }
        Ok(())
    }

    pub(crate) fn has_pending_events(&self) -> bool {
        self.docks.iter().any(MonitorDock::has_pending_events)
    }

    pub(crate) fn sync_auto_hide(
        &mut self,
        tick: &crate::features::dock::auto_hide::AutoHideTick<'_>,
    ) -> Result<bool, AppError> {
        let mut changed = false;
        let mut refresh = false;
        self.visit("monitors.auto_hide", |dock| {
            changed |= dock.sync_auto_hide(tick)?;
            refresh |= dock.display_refresh_pending();
            Ok(())
        })?;
        if refresh {
            // Recheck fullscreen even if the foreground didn't change again.
            self.request_display_sync();
        }
        Ok(changed || refresh)
    }

    pub(crate) const fn new(fullscreen_occlusion_allowed: bool) -> Self {
        Self {
            fullscreen_occlusion_allowed,
            docks: Vec::new(),
            rendered_revision: u64::MAX,
            reservation_revision: 0,
            placement_dirty: false,
            topology_dirty: true,
            topology_generation: 0,
            health: MonitorIntegrationHealth::Disabled,
        }
    }

    pub(crate) fn apply_settings(
        &mut self,
        settings: &DockSettings,
        changes: SettingsChanges,
    ) {
        self.placement_dirty |= changes.scene;
        if changes.appearance {
            for replica in &self.docks {
                backdrop::apply_dock_settings(replica.handle(), settings);
            }
        }
    }

    pub(crate) fn sync(
        &mut self,
        dock: &DockWindow,
        model: &DockRuntime,
        graphics: &mut DeviceState,
        tracker: &WindowTracker,
    ) -> Result<(), AppError> {
        let settings = model.settings();
        if !settings.show_on_all_monitors {
            self.docks.clear();
            self.topology_dirty = true;
            self.health = MonitorIntegrationHealth::Disabled;
            return Ok(());
        }

        if self.topology_dirty {
            self.recreate(dock, model, graphics)?;
        } else {
            let placement_changed = self.placement_dirty
                || self.reservation_revision != dock.reservation_revision();
            let refresh = self.rendered_revision != model.revision();
            self.visit("monitors.refresh", |replica| {
                let reposition = placement_changed || replica.display_refresh_pending();
                if refresh {
                    replica.refresh(dock, model, graphics, reposition)?;
                } else if reposition {
                    replica.reposition(dock, settings)?;
                }
                Ok(())
            })?;
        }
        self.placement_dirty = false;
        self.reservation_revision = dock.reservation_revision();
        self.rendered_revision = model.revision();
        self.sync_visibility(settings, tracker)
    }

    pub(crate) fn mark_topology_dirty(&mut self) {
        self.topology_dirty = true;
        self.request_display_sync();
    }

    fn request_display_sync(&mut self) {
        // A suggested move at unchanged DPI only needs its placement restored.
        if !self.topology_dirty {
            self.topology_dirty = self
                .docks
                .iter()
                .any(|dock| dock.display_refresh_pending() && dock.dpi_changed());
        }
        self.topology_generation = self.topology_generation.wrapping_add(1);
    }

    pub(crate) const fn topology_generation(&self) -> u64 {
        self.topology_generation
    }

    pub(crate) const fn health(&self) -> MonitorIntegrationHealth {
        self.health
    }

    pub(crate) fn replica_count(&self) -> usize {
        self.docks.len()
    }

    pub(crate) fn has_visible_dock(&self) -> bool {
        self.docks.iter().any(MonitorDock::is_visible)
    }

    pub(crate) fn diagnostic_surface_masks(&self) -> (bool, bool, bool) {
        let mut dirty = false;
        let mut animating = false;
        let mut visible = false;
        for replica in &self.docks {
            let state = replica.diagnostic_surface_state();
            dirty |= state.0;
            animating |= state.1;
            visible |= state.2;
        }
        (dirty, animating, visible)
    }

    pub(crate) fn render_frame(&mut self, pass: &mut FramePass) -> Result<(), AppError> {
        self.visit("monitors.render_frame", |replica| {
            replica.render_frame(pass)
        })
    }

    pub(crate) fn update_activity(
        &mut self,
        revision: u64,
        group: &impl Fn(usize) -> lotus_dock::activity::Activity,
    ) {
        if self.rendered_revision == revision {
            for dock in &mut self.docks {
                dock.update_activity(group);
            }
        }
    }

    pub(crate) fn invalidate(&mut self) {
        for replica in &mut self.docks {
            replica.invalidate();
        }
    }

    pub(crate) fn recover_surfaces(
        &mut self,
        device: &DeviceRecovery<'_>,
    ) -> Result<(), AppError> {
        self.visit("monitors.recover_surface", |replica| {
            replica.recover_surface(device)
        })
    }

    fn sync_visibility(
        &mut self,
        settings: &DockSettings,
        tracker: &WindowTracker,
    ) -> Result<(), AppError> {
        let hide = self.fullscreen_occlusion_allowed && settings.hide_when_fullscreen;
        if self.docks.is_empty() {
            return Ok(());
        }
        let fullscreen = if hide {
            tracker.fullscreen_display()
        } else {
            None
        };
        self.visit("monitors.sync_visibility", |replica| {
            replica.sync_visibility(fullscreen)
        })
    }

    pub(crate) fn drain_events_up_to(
        &mut self,
        graphics: &mut DeviceState,
        limit: usize,
    ) -> Result<MonitorDockEventDrain, AppError> {
        let mut drain = MonitorDockEventDrain::default();
        let mut refresh = false;
        self.visit("monitors.events", |replica| {
            let remaining = limit.saturating_sub(drain.drained_events);
            if remaining != 0 {
                let first = drain.actions.len();
                if let Err(error) =
                    replica.drain_events_up_to(graphics, remaining, &mut drain)
                {
                    drain.actions.truncate(first);
                    return Err(error);
                }
                refresh |= replica.display_refresh_pending();
            }
            Ok(())
        })?;
        if refresh {
            self.request_display_sync();
        }
        // A display change can supersede actions collected earlier in this batch.
        if self.topology_dirty {
            drain.actions.clear();
        }
        Ok(drain)
    }

    fn recreate(
        &mut self,
        dock: &DockWindow,
        model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        // Windows may move disconnected HWNDs onto the primary. Never keep
        // those windows as a fallback for a superseded topology.
        self.docks.clear();
        self.health = MonitorIntegrationHealth::Degraded;
        let mut health = MonitorIntegrationHealth::Healthy;
        let mut replacements = Vec::new();
        if let Some(windows) = health.isolate(
            "monitors.enumerate",
            dock.create_secondary_dock_windows().map_err(AppError::from),
        )? {
            for window in windows {
                let result = window
                    .map_err(AppError::from)
                    .and_then(|window| MonitorDock::create(dock, window, model, graphics));
                if let Some(replica) = health.isolate("monitors.create", result)? {
                    replacements.push(replica);
                }
            }
        }
        // Even a partial or empty result consumes this request. Only a fresh
        // topology signal or re-enabling replicas retries local failures.
        self.docks = replacements;
        self.health = health;
        self.topology_dirty = false;
        lotus_windows::diagnostics::record_diagnostic(
            "monitors.rebuilt",
            &format!(
                "replicas={} topology={} health={:?}",
                self.docks.len(),
                self.topology_generation,
                self.health
            ),
        );
        Ok(())
    }
}
