use std::time::{Duration, Instant};

use lotus_core::notification::NotificationSource;
use lotus_core::settings::{DockSettings, NotificationBadgeStyle};
use lotus_windows::taskbar_badges::{TaskbarBadgeController, is_taskbar_badge_wake};

use super::Session;

pub(super) struct NotificationBadges {
    session: Session,
    enabled: bool,
    controller: Option<TaskbarBadgeController>,
    next_start: Instant,
}

impl NotificationBadges {
    pub(super) fn new(session: Session, settings: &DockSettings) -> Self {
        let mut badges = Self {
            session,
            enabled: false,
            controller: None,
            next_start: Instant::now(),
        };
        badges.reconcile(settings);
        badges
    }

    pub(super) fn requires_maintenance(&self) -> bool {
        self.enabled
            && self
                .controller
                .as_ref()
                .is_none_or(|worker| !worker.is_running())
    }

    pub(super) fn is_wake(&self, message: u32) -> bool {
        self.controller.is_some() && is_taskbar_badge_wake(message)
    }

    pub(super) fn snapshot(&self) -> Option<Vec<NotificationSource>> {
        self.controller.as_ref()?.snapshot().ok()
    }

    /// Clear the previous snapshot on a subscription change or worker replacement.
    pub(super) fn reconcile(&mut self, settings: &DockSettings) -> bool {
        let enabled = self.session == Session::Desktop
            && settings.notification_badge_style != NotificationBadgeStyle::Off;
        if !enabled && !self.enabled {
            return false;
        }
        let mut changed = self.enabled != enabled;
        self.enabled = enabled;
        if let Some(controller) = &self.controller {
            if changed {
                controller.set_enabled(enabled);
            }
            // A failed worker may still be releasing COM objects.
            if enabled && controller.is_worker_finished() {
                self.controller = None;
                changed = true;
            }
        }
        if !enabled || self.controller.is_some() || Instant::now() < self.next_start {
            return changed;
        }

        self.next_start = Instant::now() + Duration::from_secs(5);
        match TaskbarBadgeController::start() {
            Ok(controller) => {
                self.controller = Some(controller);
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
