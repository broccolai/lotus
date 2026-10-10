use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use super::{TrayError, TrayIntegrationHealth, TrayRequest, process_request};
use crate::responsiveness::METRICS;

pub(super) struct TrayCoordinator {
    state: Arc<TrayCoordinatorState>,
}

pub(super) struct TrayCoordinatorState {
    pending: Mutex<Option<TrayRequest>>,
    wake: Condvar,
    worker_running: AtomicBool,
    recovery_epoch: AtomicU64,
    acknowledged_epoch: AtomicU64,
    activity: Mutex<()>,
}

impl TrayCoordinator {
    pub(super) fn new() -> Self {
        Self {
            state: Arc::new(TrayCoordinatorState {
                pending: Mutex::new(None),
                wake: Condvar::new(),
                worker_running: AtomicBool::new(false),
                recovery_epoch: AtomicU64::new(0),
                acknowledged_epoch: AtomicU64::new(0),
                activity: Mutex::new(()),
            }),
        }
    }

    pub(super) fn submit(&self, request: TrayRequest) -> Result<(), TrayError> {
        if !self.ensure_worker() {
            return Err(TrayError::WorkerUnavailable);
        }
        let mut pending = self
            .state
            .pending
            .lock()
            .map_err(|_| TrayError::WorkerUnavailable)?;
        let request = request.with_epoch(self.state.recovery_epoch.load(Ordering::Acquire));
        if pending.replace(request).is_some() {
            METRICS.record_flyout_superseded();
        }
        self.state.wake.notify_one();
        Ok(())
    }

    pub(super) fn recover(&self) -> TrayIntegrationHealth {
        // Serialize cancellation with submission, using only the short queue lock.
        let Ok(mut pending) = self.state.pending.lock() else {
            return TrayIntegrationHealth::Degraded;
        };
        self.state.recovery_epoch.fetch_add(1, Ordering::AcqRel);
        let pending_cleared = pending.take().is_some();
        drop(pending);
        if pending_cleared {
            crate::diagnostics::record_diagnostic(
                "tray.recovery_pending_cleared",
                "a stale flyout request was discarded",
            );
        }
        // A shell call already in flight can finish. Never wait for it on the UI
        // thread, and acknowledge recovery only after the whole request retires.
        if let Ok(_idle) = self.state.activity.try_lock() {
            self.state.acknowledge_recovery();
        }
        self.state.wake.notify_all();
        let _ = self.ensure_worker();
        let health = self.health();
        crate::diagnostics::record_diagnostic(
            "tray.recovery",
            match health {
                TrayIntegrationHealth::Healthy => "worker=healthy",
                TrayIntegrationHealth::Degraded => "worker=degraded",
            },
        );
        health
    }

    pub(super) fn health(&self) -> TrayIntegrationHealth {
        if self.state.worker_running.load(Ordering::Acquire)
            && self.state.acknowledged_epoch.load(Ordering::Acquire)
                == self.state.recovery_epoch.load(Ordering::Acquire)
        {
            TrayIntegrationHealth::Healthy
        } else {
            TrayIntegrationHealth::Degraded
        }
    }

    fn ensure_worker(&self) -> bool {
        if self
            .state
            .worker_running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return true;
        }
        let state = Arc::clone(&self.state);
        let spawned = std::thread::Builder::new()
            .name("lotus-tray-placement".to_owned())
            .spawn(move || run_worker(&state))
            .is_ok();
        if !spawned {
            self.state.worker_running.store(false, Ordering::Release);
            crate::diagnostics::record_diagnostic(
                "tray.worker_start_failed",
                "worker=unavailable",
            );
        }
        spawned
    }
}

impl TrayCoordinatorState {
    pub(super) fn is_current(&self, epoch: u64) -> bool {
        self.recovery_epoch.load(Ordering::Acquire) == epoch
    }

    pub(super) fn with_current<T>(
        &self,
        epoch: u64,
        effect: impl FnOnce() -> T,
    ) -> Option<T> {
        self.is_current(epoch).then(effect)
    }

    fn acknowledge_recovery(&self) {
        self.acknowledged_epoch.store(
            self.recovery_epoch.load(Ordering::Acquire),
            Ordering::Release,
        );
    }

    fn process_current(
        &self,
        request: TrayRequest,
        process: impl FnOnce() + std::panic::UnwindSafe,
    ) {
        let Ok(active) = self.activity.lock() else {
            return;
        };
        if self.is_current(request.epoch()) && std::panic::catch_unwind(process).is_err() {
            crate::diagnostics::record_diagnostic(
                "tray.worker_request_failed",
                "panic=contained",
            );
        }
        // Release before acknowledging: recovery can otherwise arrive between
        // the acknowledgement and unlock, then wait for an idle worker forever.
        drop(active);
        self.acknowledge_recovery();
    }
}

fn run_worker(state: &Arc<TrayCoordinatorState>) {
    let _running = WorkerRunningGuard { state };
    loop {
        let request = {
            let Ok(mut pending) = state.pending.lock() else {
                return;
            };
            while pending.is_none() {
                pending = match state.wake.wait(pending) {
                    Ok(pending) => pending,
                    Err(_) => return,
                };
            }
            pending.take()
        };
        if let Some(request) = request {
            state.process_current(request, || process_request(state, request));
        }
    }
}

struct WorkerRunningGuard<'a> {
    state: &'a TrayCoordinatorState,
}

impl Drop for WorkerRunningGuard<'_> {
    fn drop(&mut self) {
        self.state.worker_running.store(false, Ordering::Release);
    }
}
