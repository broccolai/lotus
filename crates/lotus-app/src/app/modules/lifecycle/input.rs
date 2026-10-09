use std::time::{Duration, Instant};

use lotus_core::module::{ModuleId, ModuleSet};
use lotus_core::settings::DockSettings;
use lotus_windows::input::{InputConfig, InputController};

use super::ModuleLifecycle;

impl ModuleLifecycle {
    pub(super) fn reconcile_input(
        &mut self,
        settings: &DockSettings,
        modules: ModuleSet,
        shell_effects_allowed: bool,
    ) -> bool {
        let next = InputConfig {
            windows_key_search: shell_effects_allowed
                && modules.contains(ModuleId::Search)
                && settings.search_open_with_windows_key,
            custom_alt_tab: shell_effects_allowed && modules.contains(ModuleId::AltTab),
        };
        let next = (next.windows_key_search || next.custom_alt_tab).then_some(next);
        let changed = self.input_config != next;
        if changed {
            self.input_config = next;
            self.next_input_start = Instant::now();
            self.input_unavailable = next.is_some();
            if let Some(input) = &self.input {
                input.request_stop();
            }
        }
        self.maintain_input() || changed
    }

    pub(in crate::app::modules) fn heartbeat_input(&mut self) -> bool {
        let retired = self.maintain_input();
        if let Some(input) = &self.input {
            input.heartbeat();
        }
        retired
    }

    fn maintain_input(&mut self) -> bool {
        let mut retired = false;
        if let Some(input) = &mut self.input {
            if let Err(error) = input.poll_startup() {
                self.input_unavailable = self.input_config.is_some();
                lotus_windows::diagnostics::record_error("input.startup", &error);
                retired = true;
            }
            if input.is_worker_finished() {
                // Keep the old controller through native cleanup, then discard its
                // mailbox before a new worker can publish reset sequence numbers.
                self.input = None;
                self.input_unavailable = self.input_config.is_some();
                retired = true;
            } else {
                self.input_unavailable = self.input_config.is_some() && !input.is_started();
                self.publish_input_readiness();
                return retired;
            }
        }
        let Some(config) = self.input_config else {
            self.input_unavailable = false;
            return retired;
        };
        if Instant::now() < self.next_input_start {
            return retired;
        }
        self.next_input_start = Instant::now() + Duration::from_secs(5);
        match InputController::start(config) {
            Ok(controller) => {
                self.input = Some(controller);
            }
            Err(error) => {
                self.input_unavailable = true;
                lotus_windows::diagnostics::record_error("input.enable", &error);
                lotus_windows::diagnostics::record_diagnostic(
                    "input.unavailable",
                    "configured=true fail_open=true",
                );
            }
        }
        retired
    }
}
