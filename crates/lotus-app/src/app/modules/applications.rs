use super::ModuleHost;
use crate::app::AppError;
use crate::app::applications::{ApplicationView, HydratedIconBatch};
use crate::app::dock::DockRuntime;

pub(in crate::app) enum ApplicationChange {
    None,
    Frame,
    Dock,
}

impl ApplicationChange {
    const fn from_changes(dock: bool, auxiliary: bool) -> Self {
        if dock {
            Self::Dock
        } else if auxiliary {
            Self::Frame
        } else {
            Self::None
        }
    }

    pub(in crate::app) const fn requests_frame(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub(in crate::app) const fn dock_presentation_changed(&self) -> bool {
        matches!(self, Self::Dock)
    }
}

impl ModuleHost {
    pub(in crate::app) fn reconcile_application_view(
        &mut self,
        windows: &[lotus_core::window::WindowInfo],
        settings: &lotus_core::settings::DockSettings,
        window_revision: u64,
    ) -> std::sync::Arc<ApplicationView> {
        self.applications
            .reconcile_view(windows, settings, window_revision)
    }

    pub(in crate::app) fn publish_catalog(
        &mut self,
        dock: &lotus_windows::window::DockWindow,
        dock_model: &mut DockRuntime,
        tracker: &lotus_windows::window_tracker::WindowTracker,
        graphics: &mut lotus_windows::graphics::DeviceState,
    ) -> Result<ApplicationChange, AppError> {
        // Search can open after discovery completes but before this wake runs.
        // Its generation must never gate the dock or switcher's publication.
        let previous = self.applications.view();
        let windows = tracker.current_windows();
        let applications = self.applications.reconcile_view(
            windows,
            dock_model.settings(),
            tracker.window_revision(),
        );
        let dock_changed = !std::sync::Arc::ptr_eq(&previous, &applications);
        if dock_changed {
            dock_model.rebuild(windows, applications.clone());
            self.reconcile_switcher_windows(windows, applications, graphics)?;
        }

        let catalog = self.applications.launcher_catalog(dock_model);
        let launcher_changed = self
            .launcher
            .refresh_catalog_if_ready(dock, catalog, graphics)?;
        Ok(ApplicationChange::from_changes(
            dock_changed,
            launcher_changed,
        ))
    }

    pub(in crate::app) fn drain_hydrated_icons(
        &mut self,
        dock_model: &mut DockRuntime,
    ) -> ApplicationChange {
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

        ApplicationChange::from_changes(dock_changed, launcher_changed || switcher_changed)
    }
}
