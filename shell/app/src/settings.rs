mod applications;
mod apps;
mod commit;
mod diagnostics;
mod draft;
pub(crate) mod events;
pub(crate) mod persistence;
mod pickers;
mod setup;
mod support;
mod updates;
mod window;

use applications::SettingsApplicationRecord;
use lotus_core::dock::DockItem;
use lotus_core::settings::DockSettings;
use lotus_settings_protocol::SetupOptions;
use lotus_windows::WindowHandle;
use lotus_windows::assets::icon_hydrator::{HydratedSettingsIcon, SettingsIconClient};
use lotus_windows::system::dialog::show_error;
use updates::SettingsUpdates;
pub(crate) use window::SettingsReplies;
use window::SettingsWindow;

use crate::ShellRuntime;
use crate::error::AppError;

pub(super) struct SettingsRuntime {
    dock: WindowHandle,
    icon_hydrator: SettingsIconClient,
    updates: SettingsUpdates,
    desktop_mode: lotus_settings_protocol::DesktopMode,
    window: SettingsWindow,
}

impl SettingsRuntime {
    pub(super) fn new(
        dock: WindowHandle,
        updates_allowed: bool,
        desktop_mode: lotus_settings_protocol::DesktopMode,
        icon_hydrator: SettingsIconClient,
    ) -> Self {
        Self {
            dock,
            icon_hydrator,
            updates: SettingsUpdates::new(updates_allowed),
            desktop_mode,
            window: SettingsWindow::default(),
        }
    }

    fn open_onboarding(&mut self, applied: &DockSettings) -> Result<(), AppError> {
        if self.open_at(applied, None, Some(applied.setup_options())) {
            Ok(())
        } else {
            Err(AppError::SettingsUnavailable)
        }
    }

    fn open(&mut self, applied: &DockSettings, focus: Option<&SettingsApplicationRecord>) {
        if !self.open_at(applied, focus, None) {
            show_error(
                self.dock,
                "Lotus Settings",
                &AppError::SettingsUnavailable.to_string(),
            );
        }
    }

    fn open_at(
        &mut self,
        applied: &DockSettings,
        focus: Option<&SettingsApplicationRecord>,
        setup: Option<SetupOptions>,
    ) -> bool {
        match self.window.open(
            applied,
            self.updates.state(),
            self.desktop_mode,
            focus,
            setup,
        ) {
            Ok(open) => open,
            Err(error) => {
                lotus_windows::diagnostics::record_error("settings.open_failed", &error);
                false
            }
        }
    }

    fn handle_disconnect(&mut self, applied: &DockSettings) {
        if !self.window.disconnected() {
            return;
        }
        self.icon_hydrator.request_settings(Vec::new());
        self.updates.discard_offer();
        if let Some(request) = self.window.close()
            && !self.open_at(applied, request.focus.as_ref(), request.setup)
        {
            show_error(
                self.dock,
                "Lotus Settings",
                &AppError::SettingsUnavailable.to_string(),
            );
        }
    }

    pub(super) fn drain_hydrated_application_icons(
        &mut self,
        results: impl IntoIterator<Item = HydratedSettingsIcon>,
    ) {
        for result in results {
            self.window.thumbnail(result);
        }
        self.window.flush_thumbnails();
    }
}

impl ShellRuntime {
    pub(crate) fn open_settings(&mut self) {
        self.settings.open(&self.applied, None);
    }

    pub(crate) fn open_onboarding(&mut self) -> Result<(), AppError> {
        self.settings.open_onboarding(&self.applied)
    }

    pub(crate) fn open_application_icon_manager(&mut self, item: &DockItem) {
        let application_catalog = self.applications.snapshot();
        let record = application_catalog
            .application_for_key(&item.application_key)
            .map_or_else(
                || SettingsApplicationRecord::from_dock(item, &self.applied),
                |application| {
                    SettingsApplicationRecord::from_registered(application, &self.applied)
                },
            );

        self.settings.open(&self.applied, Some(&record));
    }

    pub(crate) fn drain_update_results(&mut self) {
        self.settings
            .updates
            .drain_results(&self.settings.window, &self.session);
    }

    pub(crate) fn settings_owner(&self) -> WindowHandle {
        self.settings_foreground_owner()
            .unwrap_or(self.settings.dock)
    }

    pub(crate) fn settings_foreground_owner(&self) -> Option<WindowHandle> {
        self.settings.window.foreground_owner()
    }

    pub(crate) fn has_pending_settings_events(&self) -> bool {
        self.settings.window.pending()
    }
}
