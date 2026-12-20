use lotus_windows::graphics::GraphicsDeviceHealth;
use lotus_windows::graphics::recovery::GraphicsRecoverySchedule;
use lotus_windows::window::interaction::NativeMessage;

use super::MessageLoop;
use crate::error::AppError;

impl MessageLoop<'_, '_> {
    pub(super) fn handle_graphics_recovery_wake(
        &mut self,
        message: &NativeMessage,
    ) -> bool {
        if !self.graphics_recovery.is_wake(message) {
            return false;
        }
        if self.graphics_recovery.take_wake(message) {
            self.retry_graphics_recovery();
        }
        true
    }

    pub(super) fn schedule_graphics_recovery(&mut self) -> Result<(), AppError> {
        if self.graphics.health() != GraphicsDeviceHealth::Lost {
            return Ok(());
        }
        self.primary_dock.window().set_animation_active(false)?;
        self.primary_dock.window().set_mascot_animation_deadline(
            self.dock_model.mascot_animation_deadline(false),
        )?;
        self.shell.mark_presentations_unavailable();
        match self.graphics_recovery.schedule() {
            GraphicsRecoverySchedule::Scheduled { attempt } => {
                lotus_windows::diagnostics::record_diagnostic(
                    "graphics.recovery_scheduled",
                    &format!("attempt={attempt}"),
                );
            }
            GraphicsRecoverySchedule::Exhausted => {
                lotus_windows::diagnostics::record_diagnostic(
                    "graphics.recovery_exhausted",
                    "attempts=3",
                );
            }
            GraphicsRecoverySchedule::Pending
            | GraphicsRecoverySchedule::AlreadyExhausted
            | GraphicsRecoverySchedule::Unavailable => {}
        }
        Ok(())
    }

    fn retry_graphics_recovery(&mut self) {
        if self.graphics.ready().is_some() {
            return;
        }
        if let Err(error) = self.graphics.recover(|device| {
            self.primary_dock.recover_surface(device)?;
            self.shell.recover_surfaces(device)
        }) {
            lotus_windows::diagnostics::record_error("graphics.recovery_failed", &error);
            return;
        }
        self.shell.prepare_input_presentations(
            self.primary_dock.window(),
            self.dock_model.items(),
            self.graphics,
        );
        self.last_monitor_key = None;
        // Recovered surfaces are dirty. Present on this wake, keeping the
        // retry budget until the replacement has actually presented.
        self.request_frame();
    }
}
