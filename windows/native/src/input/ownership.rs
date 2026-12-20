use std::sync::atomic::{AtomicBool, Ordering};

static INPUT_WORKER_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Held by the worker until hook removal and replay cleanup have returned.
pub(super) struct WorkerOwnership<'a>(&'a AtomicBool);

impl WorkerOwnership<'static> {
    pub(super) fn acquire() -> Option<Self> {
        Self::claim(&INPUT_WORKER_ACTIVE)
    }
}

impl<'a> WorkerOwnership<'a> {
    fn claim(active: &'a AtomicBool) -> Option<Self> {
        active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self(active))
    }
}

impl Drop for WorkerOwnership<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
