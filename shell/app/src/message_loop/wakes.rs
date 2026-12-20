use lotus_windows::window::interaction::WorkerWake;

use super::MessageLoop;
use crate::error::AppError;
use crate::presentation::PresentationChange;

impl MessageLoop<'_, '_> {
    pub(super) fn process_wake(&mut self, wake: WorkerWake) -> Result<(), AppError> {
        let previous_size = self.dock_model.scene().desired_size();
        let dock = self.primary_dock.window();
        let mut change = match wake {
            WorkerWake::Update => {
                self.shell.drain_update_results();
                PresentationChange::None
            }
            WorkerWake::Media => {
                self.shell
                    .drain_media(dock, self.dock_model, self.graphics)?
            }
            WorkerWake::SearchCatalog => self.shell.publish_catalog(
                dock,
                self.dock_model,
                self.window_tracker,
                self.graphics,
            )?,
            WorkerWake::Icons => {
                self.shell
                    .drain_hydrated_icons(dock, self.dock_model, self.graphics)?
            }
        };
        if self.dock_model.scene().desired_size() != previous_size {
            self.primary_dock
                .resize_for_model(self.graphics, self.dock_model)?;
            change = PresentationChange::Dock;
        }
        if change == PresentationChange::Dock {
            self.primary_dock.invalidate();
        }
        if change.requests_frame() {
            self.request_frame();
        }
        Ok(())
    }

    pub(super) fn handle_input_wake(&mut self) -> bool {
        self.shell
            .handle_input_actions(
                self.primary_dock.window(),
                self.window_tracker,
                self.dock_model.items(),
                self.graphics,
            )
            .requests_frame()
    }
}
