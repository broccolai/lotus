use std::sync::Arc;

use lotus_windows::graphics::DeviceState;
use lotus_windows::window::DockWindow;
use lotus_windows::window_tracker::WindowTracker;

use super::{PresentationChange, ShellRuntime};
use crate::app::AppError;
use crate::app::applications::{ApplicationView, HydratedIconBatch};
use crate::app::dock::DockRuntime;

impl ShellRuntime {
    pub(in crate::app) fn application_view(&self) -> Arc<ApplicationView> {
        self.applications.view()
    }

    pub(in crate::app) fn reconcile_application_view(
        &mut self,
        tracker: &WindowTracker,
    ) -> Arc<ApplicationView> {
        self.applications.reconcile_view(tracker, &self.applied)
    }

    pub(in crate::app) fn publish_catalog(
        &mut self,
        dock: &DockWindow,
        dock_model: &mut DockRuntime,
        tracker: &WindowTracker,
        graphics: &mut DeviceState,
    ) -> Result<PresentationChange, AppError> {
        // A tracker update may already have published this snapshot to the
        // dock and switcher. Search still needs its own catalog refresh.
        let previous = self.applications.view();
        let windows = tracker.current_windows();
        let applications = self.reconcile_application_view(tracker);
        let dock_changed = !Arc::ptr_eq(&previous, &applications);
        if dock_changed {
            dock_model.rebuild(windows, applications.clone());
            self.reconcile_switcher_windows(windows, applications, graphics)?;
        }

        let launcher_changed = self.refresh_launcher_catalog(dock, dock_model, graphics)?;
        Ok(PresentationChange::from_changes(
            dock_changed,
            launcher_changed,
        ))
    }

    pub(in crate::app) fn refresh_launcher_catalog(
        &mut self,
        dock: &DockWindow,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<bool, AppError> {
        let catalog = self
            .applications
            .launcher_catalog(dock_model.items(), &self.applied.hidden_executables);
        self.launcher
            .refresh_catalog_if_ready(dock, catalog, graphics)
    }

    pub(in crate::app) fn drain_hydrated_icons(
        &mut self,
        dock_window: &DockWindow,
        dock_model: &mut DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<PresentationChange, AppError> {
        let HydratedIconBatch {
            launcher,
            switcher,
            dock,
            settings,
        } = self.applications.drain_hydrated_icons();

        let launcher_changed = self.launcher.drain_hydrated_icons(launcher);
        let switcher_changed = self.switcher.drain_hydrated_icons(switcher);
        let dock_changed = dock_model.drain_hydrated_window_icons(dock);
        self.settings.drain_hydrated_application_icons(settings);

        // Media without cover art falls back to the hydrated application icon.
        if dock_changed
            && self.refresh_media(dock_model)
            && self.applied.media_zone != self.applied.dock_zone
        {
            self.status.sync_media(
                dock_window,
                &self.applied,
                dock_model.media(),
                graphics,
            )?;
        }
        Ok(PresentationChange::from_changes(
            dock_changed,
            launcher_changed || switcher_changed,
        ))
    }
}
