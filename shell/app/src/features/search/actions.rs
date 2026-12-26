use lotus_core::dock::DockItem;
use lotus_search::command::CommandId;
use lotus_search::controller::SearchSubmission;
use lotus_windows::graphics::DeviceState;
use lotus_windows::system::clipboard::write_text;
use lotus_windows::system::dialog::show_error;
use lotus_windows::window::DockWindow;

use super::input_work::Operation;
use crate::ShellRuntime;
use crate::desktop::actions::{Confirmation, SystemAction, execute_system_action};
use crate::error::AppError;
use crate::features::search::LauncherEventOutcome;

impl ShellRuntime {
    pub(crate) fn toggle_launcher(
        &mut self,
        dock: &DockWindow,
        items: &[DockItem],
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        if !self.lifecycle.enabled.search {
            return Ok(());
        }

        if self.launcher.is_visible() {
            self.hide_launcher();
            return Ok(());
        }

        self.open_launcher(dock, items, graphics)
    }

    pub(crate) fn open_launcher(
        &mut self,
        dock: &DockWindow,
        items: &[DockItem],
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.applications.refresh_launcher_catalog_if_stale();
        let catalog = self
            .applications
            .launcher_catalog(items, &self.applied.hidden_executables);

        self.launcher
            .open(dock, catalog, graphics)
            .inspect_err(|error| {
                error.mark_graphics_lost(graphics);
                self.abandon_launcher();
            })
    }

    pub(crate) fn abandon_launcher(&mut self) {
        self.lifecycle.input.lose_search();
        self.hide_launcher();
        self.launcher.discard_surface();
    }

    pub(crate) fn hide_launcher(&mut self) {
        self.context_menu.close_search_popup();
        self.launcher.hide();
    }

    pub(crate) fn launcher_is_visible(&self) -> bool {
        self.launcher.is_visible()
    }

    pub(crate) fn drain_launcher_events_up_to(
        &mut self,
        dock: &DockWindow,
        graphics: &mut DeviceState,
        limit: usize,
    ) -> Result<usize, AppError> {
        let events = self.launcher.drain_events_up_to(limit);
        let drained = events.drained_count();
        let generation = self.launcher.result_generation;
        for event in events {
            // A query edit invalidates pointer events already drained from the native queue.
            if generation != self.launcher.result_generation
                && matches!(
                    event,
                    super::SearchEvent::Pointer(_)
                        | super::SearchEvent::ContextMenuRequested(_)
                )
            {
                continue;
            }
            if let Err(error) = self.dispatch_launcher_event(event, dock, graphics)
                && !error.defer_for_graphics_recovery(graphics)
            {
                return Err(error);
            }
        }
        // Process edits and dismissals already queued by the window first.
        if drained < limit
            && !self.launcher.surface.has_pending_events()
            && let Some(request) = self.launcher.input_work.take_ready()
        {
            if self.launcher.is_visible()
                && let Some(value) = request.value(&self.launcher.controller)
            {
                let result = match &request.operation {
                    Operation::Paste => self.launcher.paste(value, dock, graphics),
                    Operation::Location { anchor, .. } => self
                        .open_search_file_location_menu(
                            *anchor,
                            value.to_owned(),
                            graphics,
                        ),
                };
                if let Err(error) = result
                    && !error.defer_for_graphics_recovery(graphics)
                {
                    return Err(error);
                }
            }
            return Ok(drained + 1);
        }
        if drained < limit
            && !self.launcher.surface.has_pending_events()
            && let Some(files) = self.launcher.files.take_ready()
        {
            if self.launcher.is_visible() && !files.is_empty() {
                self.launcher.controller.append_files(files);
                if let Err(error) = self.launcher.refresh_results(dock, graphics)
                    && !error.defer_for_graphics_recovery(graphics)
                {
                    return Err(error);
                }
            }
            return Ok(drained + 1);
        }
        Ok(drained)
    }

    fn dispatch_launcher_event(
        &mut self,
        event: lotus_windows::window::SearchEvent,
        dock: &DockWindow,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.launcher.input_work.observe(event);
        let was_visible = self.launcher.is_visible();
        let outcome = self.launcher.handle_event(event, dock, graphics);
        if was_visible && !self.launcher.is_visible() {
            self.context_menu.close_search_popup();
        }
        match outcome? {
            LauncherEventOutcome::None => {}
            LauncherEventOutcome::PasteRequested => {
                self.launcher
                    .input_work
                    .request(&self.launcher.controller, Operation::Paste);
            }
            LauncherEventOutcome::Submission(submission) => {
                self.execute_search_submission(submission, dock, graphics)?;
            }
        }
        Ok(())
    }

    pub(crate) fn record_successful_launcher_launch(
        &mut self,
        entry: &lotus_core::application::ApplicationEntry,
        query: &str,
    ) {
        self.launcher.record_successful_launch(entry, query);
    }

    fn execute_search_submission(
        &mut self,
        submission: SearchSubmission,
        dock: &DockWindow,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        match submission {
            SearchSubmission::Command(command) => {
                self.execute_search_command(command, dock, graphics)?;
            }
            SearchSubmission::Calculation(value) => {
                if let Err(error) = write_text(dock.handle(), &value) {
                    show_error(
                        dock.handle(),
                        "Lotus Calculator",
                        &format!("Lotus could not copy the result.\n\n{error}"),
                    );
                }
            }
            SearchSubmission::File(path) => self.launcher.files.open(path),
            SearchSubmission::Application(entry, query) => {
                crate::applications::launch::launch_search(entry, query);
            }
        }
        Ok(())
    }

    fn execute_search_command(
        &mut self,
        command: CommandId,
        dock: &DockWindow,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let action = match command {
            CommandId::OpenSettings => {
                self.open_settings();
                return Ok(());
            }
            CommandId::OpenFiles => SystemAction::OpenFiles,
            CommandId::TaskManager => SystemAction::TaskManager,
            CommandId::OpenNetworkConnections => SystemAction::OpenNetworkSettings,
            CommandId::OpenVolumeMixer => SystemAction::OpenVolumeMixer,
            CommandId::OpenNotificationArea => {
                self.activate_status(
                    crate::presentation::visuals::SystemStatusKind::BackgroundApps,
                    self.status.status_owner().unwrap_or_else(|| dock.handle()),
                    false,
                    graphics,
                )?;
                return Ok(());
            }
            CommandId::ShowDesktop => {
                self.toggle_desktop();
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
