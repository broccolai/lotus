use lotus_windows::graphics::DeviceState;
use lotus_windows::input::{InputDelivery, PendingShortcut};
use lotus_windows::window::DockWindow;
use lotus_windows::window_tracker::WindowTracker;

use super::ModuleHost;
use crate::app::DockRuntime;

pub(in crate::app) enum InputDrainOutcome {
    NoPresentationChange,
    RequestFrame,
}

impl InputDrainOutcome {
    pub(in crate::app) const fn requests_frame(&self) -> bool {
        matches!(self, Self::RequestFrame)
    }
}

impl ModuleHost {
    pub(in crate::app) fn input_enabled(&self) -> bool {
        self.lifecycle.input.needs_heartbeat()
    }

    pub(in crate::app) fn input_healthy(&self) -> bool {
        self.lifecycle.input.healthy()
    }

    pub(in crate::app) fn heartbeat_input(
        &mut self,
        dock: &DockWindow,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> InputDrainOutcome {
        if self.lifecycle.input.heartbeat() {
            self.abandon_switcher();
        }

        if graphics.ready().is_some()
            && self.lifecycle.input.retry_due(std::time::Instant::now())
        {
            self.prepare_input_presentations(dock, dock_model, graphics);
            return InputDrainOutcome::RequestFrame;
        }
        InputDrainOutcome::NoPresentationChange
    }

    pub(in crate::app) fn runtime_capabilities_ready(&self) -> bool {
        self.lifecycle.input.capabilities_ready()
    }

    pub(in crate::app) fn mark_presentations_unavailable(&mut self) {
        self.lifecycle
            .input
            .set_ready(lotus_windows::input::InputReadiness::default());
    }

    pub(in crate::app) fn handle_input_actions(
        &mut self,
        dock: &DockWindow,
        tracker: &WindowTracker,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> InputDrainOutcome {
        let Some(mut batch) = self.lifecycle.input.drain() else {
            return InputDrainOutcome::NoPresentationChange;
        };

        let mut changed = false;
        while let Some(event) = batch.next_delivery() {
            match event {
                InputDelivery::BeginSwitcher(direction, shortcut) => {
                    let foreground = lotus_windows::activation::foreground_window();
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
                        // Cleanup may have retired this sequence during native preparation.
                        self.abandon_switcher();
                    }
                }
                InputDelivery::CycleSwitcher(delta) => self.switcher.cycle_by(delta),
                InputDelivery::CommitSwitcher => self.switcher.commit(),
                InputDelivery::DismissSwitcher => self.switcher.hide(),
                InputDelivery::ToggleSearch(shortcut) => {
                    changed |=
                        self.toggle_search_from_input(shortcut, dock, dock_model, graphics);
                    continue;
                }
            }
            changed = true;
        }

        if changed {
            InputDrainOutcome::RequestFrame
        } else {
            InputDrainOutcome::NoPresentationChange
        }
    }

    fn toggle_search_from_input(
        &mut self,
        shortcut: PendingShortcut<'_>,
        dock: &DockWindow,
        dock_model: &DockRuntime,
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
        if let Err(error) = self.open_launcher(dock, dock_model, graphics) {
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
