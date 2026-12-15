mod applications;
mod apps;
mod draft;
mod pickers;
mod setup;
mod updates;
mod window;

use applications::SettingsApplicationRecord;
use draft::settings_snapshot;
use lotus_core::settings::DockSettings;
use lotus_settings_protocol::{
    Reply, Request, Setup, SetupMode, SetupOutcome, SupportAction,
};
use lotus_windows::WindowHandle;
use lotus_windows::icon_hydrator::{HydratedSettingsIcon, SettingsIconClient};
use lotus_windows::startup::StartupMode;
use updates::SettingsUpdates;
pub(in crate::app) use window::SettingsReplies;
use window::{SettingsWindow, SetupStage};

use super::ModuleHost;
use crate::app::settings_persistence::SettingsPersistence;
use crate::app::{AppError, DockRuntime};

/// Only actions that need desktop integration or process restart leave this module.
pub(in crate::app) enum SettingsEvent {
    Handled,
    Support(SupportAction, SettingsReplies),
    RestartSetup(SettingsReplies),
}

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
        if self.open_at(
            applied,
            None,
            Some(Setup {
                mode: SetupMode::Required,
                options: applied.setup_options(),
            }),
        ) {
            Ok(())
        } else {
            Err(AppError::SettingsUnavailable)
        }
    }

    fn open(&mut self, applied: &DockSettings, focus: Option<&SettingsApplicationRecord>) {
        if !self.open_at(applied, focus, None) {
            lotus_windows::dialog::show_error(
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
        setup: Option<Setup>,
    ) -> bool {
        match self.window.open(
            applied,
            self.updates.allowed(),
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

    fn handle_disconnect(&mut self) -> bool {
        if !self.window.disconnected() {
            return false;
        }
        let required = self.window.setup_stage().is_some_and(SetupStage::required);
        self.icon_hydrator.request_settings(Vec::new());
        self.window.close();
        self.updates.discard_offer();
        if required {
            // The dock is hidden until setup finishes. Don't leave an invisible process.
            lotus_windows::dialog::show_error(
                self.dock,
                "Lotus setup",
                "Setup closed unexpectedly. Open Lotus again to continue.",
            );
            lotus_windows::interaction::request_exit(0);
        }
        required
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

impl ModuleHost {
    pub(in crate::app) fn open_settings(&mut self, dock_model: &DockRuntime) {
        self.settings.open(dock_model.settings(), None);
    }

    pub(in crate::app) fn open_onboarding(
        &mut self,
        applied: &DockSettings,
    ) -> Result<(), AppError> {
        self.settings.open_onboarding(applied)
    }

    pub(in crate::app) fn open_application_icon_manager(
        &mut self,
        dock_model: &DockRuntime,
        source_index: usize,
    ) {
        let Some(item) = dock_model.item(source_index) else {
            return;
        };
        let application_catalog = self.applications.snapshot();
        let record = application_catalog
            .application_index_for_key(&item.application_key)
            .and_then(|index| application_catalog.applications.get(index))
            .map_or_else(
                || SettingsApplicationRecord::from_dock(item, dock_model.settings()),
                |application| {
                    SettingsApplicationRecord::from_registered(
                        application,
                        dock_model.settings(),
                    )
                },
            );

        self.settings.open(dock_model.settings(), Some(&record));
    }

    pub(in crate::app) fn handle_settings_disconnect(&mut self) -> bool {
        self.settings.handle_disconnect()
    }

    pub(in crate::app) fn drain_update_results(&mut self) {
        self.settings.updates.drain_results(&self.settings.window);
    }

    pub(in crate::app) fn settings_owner(&self) -> WindowHandle {
        self.settings_foreground_owner()
            .unwrap_or(self.settings.dock)
    }

    pub(in crate::app) fn settings_foreground_owner(&self) -> Option<WindowHandle> {
        self.settings.window.foreground_owner()
    }

    pub(in crate::app) fn begin_setup_replay(&mut self, applied: &DockSettings) -> bool {
        self.settings.window.begin_setup_replay(applied)
    }

    pub(in crate::app) fn setup_saved(
        &mut self,
        generation: u64,
        mode: SetupMode,
        replies: SettingsReplies,
        applied: &DockSettings,
    ) -> SettingsEvent {
        self.settings
            .window
            .finish_setup(generation, mode, replies, applied)
    }

    pub(in crate::app) fn settings_applied(
        &mut self,
        generation: u64,
        replies: &SettingsReplies,
        applied: &DockSettings,
    ) {
        self.settings.window.app_icons_saved(generation, applied);
        let _ = replies.try_send(Reply::Applied(settings_snapshot(applied)));
    }

    pub(in crate::app) fn has_pending_settings_events(&self) -> bool {
        self.settings.window.pending()
    }

    pub(in crate::app) fn dispatch_settings_request(
        &mut self,
        dock: &DockRuntime,
        persistence: &SettingsPersistence,
        mode: StartupMode,
    ) -> Option<SettingsEvent> {
        let window = &mut self.settings.window;
        let (generation, request, replies) = window.next()?;
        if window.setup_stage().is_some() && !matches!(request, Request::Setup(_)) {
            let _ = replies.try_send(Reply::Setup(SetupOutcome::Failed));
            return Some(SettingsEvent::Handled);
        }
        let reply = match request {
            Request::Apply(change) => {
                window.apply(generation, &change, &replies, dock, persistence, mode)
            }
            Request::ChooseMascot => Some(Reply::MascotPicked(
                window.pick_mascot(persistence.directory()),
            )),
            Request::Apps(request) => {
                let catalog = self.applications.snapshot();
                let (page, icons) = window.app_request(
                    request,
                    dock.settings(),
                    &catalog,
                    dock.items(),
                    persistence.directory(),
                );
                self.settings.icon_hydrator.request_settings(icons);
                Some(Reply::Apps(page))
            }
            Request::Update(action) => {
                self.settings.updates.handle_action(
                    window,
                    action,
                    dock.settings().update_channel,
                    mode,
                );
                None
            }
            Request::Support(action) => {
                return Some(SettingsEvent::Support(action, replies));
            }
            Request::Setup(action) => {
                return Some(window.handle_setup(
                    generation,
                    action,
                    replies,
                    dock,
                    persistence,
                ));
            }
        };
        if let Some(reply) = reply {
            let _ = replies.try_send(reply);
        }
        Some(SettingsEvent::Handled)
    }
}
