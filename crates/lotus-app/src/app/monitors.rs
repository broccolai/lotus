use lotus_core::settings::{DockSettings, SettingsChanges};
use lotus_ui::frame::FramePass;
use lotus_windows::graphics::{DeviceRecovery, DeviceState};
use lotus_windows::window::DockWindow;
use lotus_windows::window_tracker::WindowTracker;

use crate::app::dock::pointer::DockAction;
use crate::app::{AppError, DockRuntime};

mod replica;

use self::replica::MonitorDock;

pub(super) struct MonitorDockEventDrain {
    pub(super) actions: Vec<DockAction>,
    pub(super) drained_events: usize,
}

pub(super) struct MonitorDocks {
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
pub(super) enum MonitorIntegrationHealth {
    Disabled,
    Healthy,
    Degraded,
}

impl MonitorDocks {
    pub(super) fn has_pending_events(&self) -> bool {
        self.docks.iter().any(MonitorDock::has_pending_events)
    }

    pub(super) fn sync_auto_hide(
        &mut self,
        tick: &crate::app::auto_hide::AutoHideTick<'_>,
    ) -> Result<bool, AppError> {
        let mut changed = false;
        let mut refresh = false;
        for dock in &mut self.docks {
            changed |= dock.sync_auto_hide(tick)?;
            refresh |= dock.display_refresh_pending();
        }
        if refresh {
            // Recheck fullscreen even if the foreground didn't change again.
            self.request_display_sync();
        }
        Ok(changed || refresh)
    }

    pub(super) const fn new(fullscreen_occlusion_allowed: bool) -> Self {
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

    pub(super) fn apply_settings(
        &mut self,
        settings: &DockSettings,
        changes: SettingsChanges,
    ) {
        self.placement_dirty |= changes.scene;
        if changes.appearance {
            for replica in &self.docks {
                lotus_windows::backdrop::apply_dock_settings(replica.handle(), settings);
            }
        }
    }

    pub(super) fn sync(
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
            if let Err(error) = self.recreate(dock, model, graphics) {
                self.record_recovery_failure(&error);
                return Err(error);
            }
        } else {
            let reservation_changed =
                self.reservation_revision != dock.reservation_revision();
            for replica in &mut self.docks {
                let reposition = self.placement_dirty
                    || reservation_changed
                    || replica.display_refresh_pending();
                if self.rendered_revision != model.revision() {
                    replica.refresh(dock, model, graphics, reposition)?;
                } else if reposition {
                    replica.reposition(dock, settings)?;
                }
            }
        }
        self.placement_dirty = false;
        self.reservation_revision = dock.reservation_revision();
        self.rendered_revision = model.revision();
        self.sync_visibility(settings, tracker)
    }

    pub(super) fn mark_topology_dirty(&mut self) {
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

    pub(super) const fn topology_generation(&self) -> u64 {
        self.topology_generation
    }

    pub(super) const fn health(&self) -> MonitorIntegrationHealth {
        self.health
    }

    pub(super) fn replica_count(&self) -> usize {
        self.docks.len()
    }

    pub(super) fn has_visible_dock(&self) -> bool {
        self.docks.iter().any(MonitorDock::is_visible)
    }

    pub(super) fn diagnostic_surface_masks(&self) -> (bool, bool, bool) {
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

    pub(super) fn render_frame(&mut self, pass: &mut FramePass) -> Result<(), AppError> {
        for replica in &mut self.docks {
            replica.render_frame(pass)?;
        }
        Ok(())
    }

    pub(super) fn update_activity(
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

    pub(super) fn invalidate(&mut self) {
        for replica in &mut self.docks {
            replica.invalidate();
        }
    }

    pub(super) fn recover_surfaces(
        &mut self,
        device: &DeviceRecovery<'_>,
    ) -> Result<(), AppError> {
        for replica in &mut self.docks {
            replica.recover_surface(device)?;
        }
        Ok(())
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
        for replica in &mut self.docks {
            replica.sync_visibility(fullscreen)?;
        }
        Ok(())
    }

    pub(super) fn drain_events_up_to(
        &mut self,
        graphics: &mut DeviceState,
        limit: usize,
    ) -> Result<MonitorDockEventDrain, AppError> {
        let mut actions = Vec::new();
        let mut refresh = false;
        let mut drained = 0;
        for replica in &mut self.docks {
            let remaining = limit.saturating_sub(drained);
            if remaining == 0 {
                break;
            }
            drained += replica.drain_events_up_to(graphics, remaining, &mut actions)?;
            refresh |= replica.display_refresh_pending();
        }
        if refresh {
            self.request_display_sync();
        }
        // A display change can supersede actions collected earlier in this batch.
        if self.topology_dirty {
            actions.clear();
        }
        Ok(MonitorDockEventDrain {
            actions,
            drained_events: drained,
        })
    }

    fn recreate(
        &mut self,
        dock: &DockWindow,
        model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let windows = dock.create_secondary_dock_windows()?;
        lotus_windows::diagnostics::record_diagnostic(
            "monitors.recovery_requested",
            &format!(
                "previous_replicas={} topology={}",
                self.docks.len(),
                self.topology_generation
            ),
        );
        // Build the whole replacement before publishing any of its windows.
        self.docks = windows
            .into_iter()
            .map(|window| MonitorDock::create(dock, window, model, graphics))
            .collect::<Result<_, _>>()?;
        self.topology_dirty = false;
        self.health = MonitorIntegrationHealth::Healthy;
        lotus_windows::diagnostics::record_diagnostic(
            "monitors.recovered",
            &format!(
                "replicas={} topology={}",
                self.docks.len(),
                self.topology_generation
            ),
        );
        Ok(())
    }

    fn record_recovery_failure(&mut self, error: &AppError) {
        // The previous HWNDs belong to a superseded topology. Windows can move
        // them onto the primary screen when their displays disappear.
        self.docks.clear();
        self.health = MonitorIntegrationHealth::Degraded;
        lotus_windows::diagnostics::record_error("monitors.recovery_failed", error);
    }
}
