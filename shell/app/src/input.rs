pub(crate) mod worker;

use lotus_core::dock::DockItem;
use lotus_windows::applications::activation::foreground_window;
use lotus_windows::applications::window_tracker::WindowTracker;
use lotus_windows::graphics::DeviceState;
use lotus_windows::input::{InputDelivery, PendingShortcut};
use lotus_windows::window::DockWindow;

use crate::ShellRuntime;
use crate::presentation::PresentationChange;

impl ShellRuntime {
    pub(crate) fn input_enabled(&self) -> bool {
        self.lifecycle.input.needs_heartbeat()
    }

    pub(crate) fn input_healthy(&self) -> bool {
        self.lifecycle.input.healthy()
    }

    pub(crate) fn heartbeat_input(
        &mut self,
        dock: &DockWindow,
        items: &[DockItem],
        graphics: &mut DeviceState,
    ) -> PresentationChange {
        if self.lifecycle.input.heartbeat() {
            self.abandon_switcher();
        }

        if graphics.ready().is_some()
            && self.lifecycle.input.retry_due(std::time::Instant::now())
        {
            self.prepare_input_presentations(dock, items, graphics);
            return PresentationChange::Frame;
        }
        PresentationChange::None
    }

    pub(crate) fn runtime_capabilities_ready(&self) -> bool {
        self.lifecycle.input.capabilities_ready()
    }

    pub(crate) fn mark_presentations_unavailable(&mut self) {
        self.lifecycle
            .input
            .set_ready(lotus_windows::input::InputReadiness::default());
    }

    pub(crate) fn handle_input_actions(
        &mut self,
        dock: &DockWindow,
        tracker: &WindowTracker,
        items: &[DockItem],
        graphics: &mut DeviceState,
    ) -> PresentationChange {
        let Some(mut batch) = self.lifecycle.input.drain() else {
            return PresentationChange::None;
        };

        let mut changed = false;
        while let Some(event) = batch.next_delivery() {
            match event {
                InputDelivery::BeginSwitcher(direction, shortcut) => {
                    let foreground = foreground_window();
                    if let Err(error) = self.switcher.begin(
                        direction,
                        foreground,
                        tracker.current_windows(),
                        self.applications.view(),
                        graphics,
                    ) {
                        error.mark_graphics_lost(graphics);
                        lotus_windows::diagnostics::record_error("alt_tab.begin", &error);
                        self.abandon_switcher();
                        shortcut.reject();
                    } else if !shortcut.claim() {
                        // A retired sequence cancels the session. The prepared
                        // surface is still usable by the next shortcut.
                        self.switcher.hide();
                    }
                }
                InputDelivery::CycleSwitcher(delta) => self.switcher.cycle_by(delta),
                InputDelivery::CommitSwitcher => self.switcher.commit(),
                InputDelivery::DismissSwitcher => self.switcher.hide(),
                InputDelivery::ToggleSearch(shortcut) => {
                    changed |=
                        self.toggle_search_from_input(shortcut, dock, items, graphics);
                    continue;
                }
            }
            changed = true;
        }

        if changed {
            PresentationChange::Frame
        } else {
            PresentationChange::None
        }
    }

    fn toggle_search_from_input(
        &mut self,
        shortcut: PendingShortcut<'_>,
        dock: &DockWindow,
        items: &[DockItem],
        graphics: &mut DeviceState,
    ) -> bool {
        if self.launcher_is_visible() {
            if !shortcut.claim() {
                return false;
            }
            self.hide_launcher();
            return true;
        }

        // Opening can fail or outlive the input sequence. Claim only after it succeeds.
        if let Err(error) = self.open_launcher(dock, items, graphics) {
            lotus_windows::diagnostics::record_error("input.search", &error);
            shortcut.reject();
            return true;
        }
        if !shortcut.claim() {
            self.hide_launcher();
        }
        true
    }
}
