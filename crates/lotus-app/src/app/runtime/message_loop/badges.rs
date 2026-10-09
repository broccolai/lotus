use std::time::{Duration, Instant};

use lotus_core::settings::NotificationBadgeStyle;
use lotus_windows::taskbar_badges::TaskbarBadgeController;

use super::MessageLoop;
use crate::app::{DockRuntime, RuntimeServices};

fn requested(runtime: &RuntimeServices<'_>, model: &DockRuntime) -> bool {
    runtime.startup_mode.allows_shell_integration()
        && !runtime.onboarding_required
        && model.settings().notification_badge_style != NotificationBadgeStyle::Off
}

pub(super) fn maintenance_required(
    runtime: &RuntimeServices<'_>,
    model: &DockRuntime,
) -> bool {
    requested(runtime, model)
        && runtime
            .taskbar_badges
            .as_ref()
            .is_none_or(|controller| !controller.is_running())
}

impl MessageLoop<'_, '_> {
    pub(super) fn maintain_notification_badges(&mut self) -> bool {
        let enabled = requested(self.runtime, self.dock_model);
        let mut changed = false;
        if let Some(controller) = &self.runtime.taskbar_badges {
            changed = controller.set_enabled(enabled);
            if enabled && controller.is_worker_finished() {
                self.runtime.taskbar_badges = None;
                changed = true;
            }
        }
        if changed {
            self.dock_model.set_notifications(Vec::new());
        }
        if !enabled {
            return changed;
        }
        if self.runtime.taskbar_badges.is_some()
            || Instant::now() < self.runtime.next_badge_start
        {
            return changed;
        }
        self.runtime.next_badge_start = Instant::now() + Duration::from_secs(5);
        match TaskbarBadgeController::start() {
            Ok(controller) => {
                self.runtime.taskbar_badges = Some(controller);
                true
            }
            Err(error) => {
                lotus_windows::diagnostics::record_error(
                    "taskbar_badges.worker_dispatch",
                    &error,
                );
                changed
            }
        }
    }
}
