use std::time::{Duration, Instant};

use lotus_core::module::{ModuleId, ModuleSet};
use lotus_core::settings::DockSettings;
use lotus_windows::input::{
    InputActionBatch, InputConfig, InputController, InputReadiness,
};

use crate::app::Session;

const WORKER_RETRY: Duration = Duration::from_secs(5);
const PRESENTATION_RETRY: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(in crate::app::modules) struct InputRuntime {
    requested: InputConfig,
    worker: Option<InputController>,
    next_start: Option<Instant>,
    ready: InputReadiness,
    next_prepare: Option<Instant>,
}

fn requested_shortcuts(
    session: Session,
    settings: &DockSettings,
    modules: ModuleSet,
) -> InputConfig {
    if !session.integrates_shell() {
        return InputConfig::default();
    }
    InputConfig {
        windows_key_search: modules.contains(ModuleId::Search)
            && settings.search_open_with_windows_key,
        custom_alt_tab: modules.contains(ModuleId::AltTab),
    }
}

impl InputRuntime {
    pub(super) fn configure(
        &mut self,
        session: Session,
        settings: &DockSettings,
        modules: ModuleSet,
    ) -> bool {
        let requested = requested_shortcuts(session, settings, modules);
        let changed = self.requested != requested;
        if changed {
            self.requested = requested;
            self.next_start = None;
            self.next_prepare = None;
            if let Some(worker) = &mut self.worker {
                worker.request_stop();
            }
        }
        self.maintain(Instant::now()) || changed
    }

    pub(in crate::app::modules) fn needs_heartbeat(&self) -> bool {
        self.requested != InputConfig::default() || self.worker.is_some()
    }

    pub(in crate::app::modules) fn healthy(&self) -> bool {
        self.worker.as_ref().map_or(
            self.requested == InputConfig::default(),
            InputController::is_healthy,
        )
    }

    pub(in crate::app::modules) fn capabilities_ready(&self) -> bool {
        self.healthy() && self.missing().is_empty()
    }

    pub(in crate::app::modules) fn drain(&self) -> Option<InputActionBatch> {
        self.worker
            .as_ref()
            .and_then(InputController::drain_action_batch)
    }

    pub(in crate::app::modules) fn heartbeat(&mut self) -> bool {
        let retired = self.maintain(Instant::now());
        if let Some(worker) = &self.worker {
            worker.heartbeat();
        }
        retired
    }

    pub(in crate::app::modules) fn set_ready(&mut self, ready: InputReadiness) {
        if self.ready == ready {
            return;
        }
        self.ready = ready;
        if self.missing().is_empty() {
            self.next_prepare = None;
        }
        if let Some(worker) = &self.worker {
            worker.set_capability_readiness(self.readiness());
        }
    }

    pub(in crate::app::modules) fn lose_search(&mut self) {
        self.set_ready(InputReadiness {
            search: false,
            ..self.ready
        });
    }

    pub(in crate::app::modules) fn lose_switcher(&mut self) {
        self.set_ready(InputReadiness {
            switcher: false,
            ..self.ready
        });
    }

    fn readiness(&self) -> InputReadiness {
        InputReadiness {
            search: self.requested.windows_key_search && self.ready.search,
            switcher: self.requested.custom_alt_tab && self.ready.switcher,
        }
    }

    fn missing(&self) -> MissingPresentations {
        MissingPresentations {
            search: self.requested.windows_key_search && !self.ready.search,
            switcher: self.requested.custom_alt_tab && !self.ready.switcher,
        }
    }

    pub(in crate::app::modules) fn prepare(
        &mut self,
        now: Instant,
    ) -> MissingPresentations {
        let missing = self.missing();
        if !missing.is_empty() {
            self.next_prepare = Some(now + PRESENTATION_RETRY);
        }
        missing
    }

    pub(in crate::app::modules) fn retry_due(&self, now: Instant) -> bool {
        !self.missing().is_empty()
            && self.next_prepare.is_none_or(|deadline| now >= deadline)
    }

    fn maintain(&mut self, now: Instant) -> bool {
        let ready = self.readiness();
        let retired = self.worker.is_some();
        if let Some(worker) = &mut self.worker {
            if let Err(error) = worker.poll_startup(ready) {
                lotus_windows::diagnostics::record_error("input.startup", &error);
            }
            if !worker.is_worker_finished() {
                return false;
            }

            // Retire the old mailbox before a replacement can reuse sequence IDs.
            self.worker = None;
        }
        if self.requested == InputConfig::default()
            || self.next_start.is_some_and(|deadline| now < deadline)
        {
            return retired;
        }
        self.next_start = Some(now + WORKER_RETRY);
        match InputController::start(self.requested) {
            Ok(controller) => self.worker = Some(controller),
            Err(error) => {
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

pub(in crate::app::modules) struct MissingPresentations {
    pub(in crate::app::modules) search: bool,
    pub(in crate::app::modules) switcher: bool,
}

impl MissingPresentations {
    const fn is_empty(&self) -> bool {
        !self.search && !self.switcher
    }
}
