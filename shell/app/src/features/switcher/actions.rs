use lotus_core::window::{WindowId, WindowInfo};
use lotus_windows::graphics::DeviceState;

use crate::ShellRuntime;
use crate::error::AppError;

impl ShellRuntime {
    pub(crate) fn abandon_switcher(&mut self) {
        self.lifecycle.input.lose_switcher();
        self.switcher.abandon();
    }

    pub(crate) fn record_switcher_foreground(
        &mut self,
        foreground: Option<WindowId>,
        windows: &[WindowInfo],
    ) {
        self.switcher.record_foreground(foreground.and_then(|id| {
            windows
                .iter()
                .find(|window| window.id == id)
                .map(WindowInfo::key)
        }));
    }

    pub(crate) fn reconcile_switcher_windows(
        &mut self,
        windows: &[WindowInfo],
        applications: std::sync::Arc<crate::applications::ApplicationView>,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.switcher
            .reconcile_windows(windows, applications, graphics)
    }

    pub(crate) fn drain_switcher_events_up_to(
        &mut self,
        graphics: &mut DeviceState,
        limit: usize,
    ) -> usize {
        let events = self.switcher.drain_events_up_to(limit);
        let drained = events.drained_count();
        for event in events {
            if let Err(error) = self.switcher.handle_window_event(event, graphics) {
                if error.defer_for_graphics_recovery(graphics) {
                    continue;
                }
                lotus_windows::diagnostics::record_error("alt_tab.event", &error);
                self.abandon_switcher();
            }
        }
        drained
    }

    pub(crate) fn has_pending_switcher_events(&self) -> bool {
        self.switcher.has_pending_events()
    }
}
