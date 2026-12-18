use lotus_core::module::ModuleId;
use lotus_search::command::CommandId;
use lotus_windows::clipboard::{read_text, write_text};
use lotus_windows::dialog::show_error;
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::DockWindow;

use super::ModuleHost;
use crate::app::AppError;
use crate::app::dock::DockRuntime;
use crate::app::launcher::{LauncherEventOutcome, LauncherSubmission};
use crate::app::system_actions::{Confirmation, SystemAction, execute_system_action};

impl ModuleHost {
    pub(in crate::app) fn toggle_launcher(
        &mut self,
        dock: &DockWindow,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        if !self.lifecycle.is_enabled(ModuleId::Search) {
            return Ok(());
        }

        if self.launcher.is_visible() {
            self.hide_launcher();
            return Ok(());
        }

        self.open_launcher(dock, dock_model, graphics)
    }

    pub(super) fn open_launcher(
        &mut self,
        dock: &DockWindow,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.applications.refresh_launcher_catalog_if_stale();
        let catalog = self.applications.launcher_catalog(dock_model);

        self.launcher
            .open(dock, catalog, graphics)
            .inspect_err(|error| {
                error.mark_graphics_lost(graphics);
                self.abandon_launcher();
            })
    }

    pub(super) fn abandon_launcher(&mut self) {
        self.lifecycle.input.lose_search();
        self.hide_launcher();
        self.launcher.discard_surface();
    }

    pub(in crate::app) fn hide_launcher(&mut self) {
        self.context_menu.close_search_popup();
        self.launcher.hide();
    }

    pub(in crate::app) fn launcher_is_visible(&self) -> bool {
        self.launcher.is_visible()
    }

    pub(in crate::app) fn advance_launcher_animation(&mut self) {
        self.launcher.advance_animation();
    }

    pub(in crate::app) fn drain_launcher_events_up_to(
        &mut self,
        dock: &DockWindow,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
        limit: usize,
    ) -> Result<usize, AppError> {
        let events = self.launcher.drain_events_up_to(limit);
        let drained = events.drained_count();
        for event in events {
            if let Err(error) =
                self.dispatch_launcher_event(event, dock, dock_model, graphics)
                && !error.defer_for_graphics_recovery(graphics)
            {
                return Err(error);
            }
        }
        Ok(drained)
    }

    fn dispatch_launcher_event(
        &mut self,
        event: lotus_windows::window::SearchEvent,
        dock: &DockWindow,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let was_visible = self.launcher.is_visible();
        let outcome = self.launcher.handle_event(event, dock, graphics);
        if was_visible && !self.launcher.is_visible() {
            self.context_menu.close_search_popup();
        }
        match outcome? {
            LauncherEventOutcome::None => {}
            LauncherEventOutcome::PasteRequested => {
                if let Ok(text) = read_text() {
                    self.launcher.paste(&text, dock, graphics)?;
                }
            }
            LauncherEventOutcome::Submission(submission) => {
                self.execute_search_submission(submission, dock, dock_model, graphics)?;
            }
            LauncherEventOutcome::OpenFileLocation { anchor, path } => {
                self.open_search_file_location_menu(anchor, path, graphics)?;
            }
        }
        Ok(())
    }

    pub(in crate::app) fn record_successful_launcher_launch(
        &mut self,
        entry: &lotus_core::search::ApplicationEntry,
    ) {
        self.launcher.record_successful_launch(entry);
    }

    fn execute_search_submission(
        &mut self,
        submission: LauncherSubmission,
        dock: &DockWindow,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        match submission {
            LauncherSubmission::Command(command) => {
                self.execute_search_command(command, dock, dock_model, graphics)?;
            }
            LauncherSubmission::Calculation(value) => {
                if let Err(error) = write_text(dock.handle(), &value) {
                    show_error(
                        dock.handle(),
                        "Lotus Calculator",
                        &format!("Lotus could not copy the result.\n\n{error}"),
                    );
                }
            }
            LauncherSubmission::Application(entry) => {
                let name = entry.name.clone();
                if let Err(error) = crate::app::shell_launch::launch_search(entry) {
                    crate::app::shell_launch::report_failure(&name, &error);
                }
            }
        }
        Ok(())
    }

    fn execute_search_command(
        &mut self,
        command: CommandId,
        dock: &DockWindow,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let action = match command {
            CommandId::OpenSettings => {
                self.open_settings(dock_model);
                return Ok(());
            }
            CommandId::OpenFiles => SystemAction::OpenFiles,
            CommandId::TaskManager => SystemAction::TaskManager,
            CommandId::OpenNetworkConnections => SystemAction::OpenNetworkSettings,
            CommandId::OpenVolumeMixer => SystemAction::OpenVolumeMixer,
            CommandId::OpenNotificationArea => {
                self.activate_status(
                    crate::app::visuals::SystemStatusKind::BackgroundApps,
                    self.status.status_owner().unwrap_or_else(|| dock.handle()),
                    graphics,
                )?;
                return Ok(());
            }
            CommandId::ShowDesktop => {
                self.toggle_desktop(dock.handle());
                return Ok(());
            }
            CommandId::SignOut => SystemAction::SignOut,
            CommandId::LockComputer => SystemAction::LockComputer,
            CommandId::RestartComputer => SystemAction::RestartComputer {
                confirmation: Confirmation::Required,
            },
            CommandId::ShutDownComputer => SystemAction::ShutDownComputer {
                confirmation: Confirmation::Required,
            },
            CommandId::QuitLotus => SystemAction::QuitLotus,
        };

        execute_system_action(action, dock.handle());
        Ok(())
    }
}
