use lotus_windows::applications::window_tracker::WindowTracker;
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::DockWindow;

use crate::ShellRuntime;
use crate::error::AppError;
use crate::features::dock::DockRuntime;
use crate::presentation::monitors::{MonitorDockEventDrain, MonitorIntegrationHealth};

impl ShellRuntime {
    pub(crate) fn refresh_placement(
        &mut self,
        dock: &DockWindow,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.monitors.mark_topology_dirty();
        self.sync_status(dock, dock_model, graphics)?;
        if self.launcher.is_visible() {
            self.launcher.refresh_placement(dock, graphics)?;
        }
        Ok(())
    }

    pub(crate) fn sync_monitor_docks(
        &mut self,
        dock: &DockWindow,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
        window_tracker: &WindowTracker,
    ) -> Result<(), AppError> {
        // OLE registration belongs to the dock even when the tray is absent
        // or its button revision is unchanged.
        let hover_slots = dock.drag_hover().map(|hover| {
            let slots = dock_model.button_slots(dock_model.scene());
            hover.update(slots.clone());
            slots
        });
        if let Some(tray) = self.desktop.tray() {
            // Button lifetime follows tracked windows. Artwork can temporarily
            // disappear while regrouping, changing DPI or hydrating a new icon.
            let windows = dock_model
                .items()
                .iter()
                .filter(|_| self.applied.show_app_dock)
                .flat_map(|app| app.windows.iter());
            tray.sync_buttons(dock.handle(), dock_model.revision(), windows, || {
                hover_slots.unwrap_or_else(|| dock_model.button_slots(dock_model.scene()))
            });
        }
        self.monitors
            .sync(dock, dock_model, graphics, window_tracker)
    }

    pub(crate) fn drain_monitor_dock_events_up_to(
        &mut self,
        graphics: &mut DeviceState,
        limit: usize,
    ) -> Result<MonitorDockEventDrain, AppError> {
        self.monitors.drain_events_up_to(graphics, limit)
    }

    pub(crate) fn has_pending_monitor_events(&self) -> bool {
        self.monitors.has_pending_events()
    }

    pub(crate) const fn monitor_topology_generation(&self) -> u64 {
        self.monitors.topology_generation()
    }

    pub(crate) const fn monitor_integration_health(&self) -> MonitorIntegrationHealth {
        self.monitors.health()
    }

    pub(crate) fn monitor_replica_count(&self) -> usize {
        self.monitors.replica_count()
    }

    pub(crate) fn has_visible_monitor_dock(&self) -> bool {
        self.monitors.has_visible_dock()
    }

    pub(crate) fn sync_monitor_auto_hide(
        &mut self,
        tick: &crate::features::dock::auto_hide::AutoHideTick<'_>,
    ) -> Result<bool, AppError> {
        self.monitors.sync_auto_hide(tick)
    }
}
