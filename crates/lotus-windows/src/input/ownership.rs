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

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::{Arc, mpsc};
    use std::thread;
    use std::time::Duration;

    use super::*;

    #[test]
    fn unfinished_cleanup_keeps_the_worker_claim_after_its_controller_is_gone() {
        let active = Arc::new(AtomicBool::new(false));
        let worker_active = Arc::clone(&active);
        let (started, ready) = mpsc::sync_channel(1);
        let (resume, paused) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            let _ownership = WorkerOwnership::claim(&worker_active).unwrap();
            started.send(()).unwrap();
            paused.recv().unwrap();
        });
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(WorkerOwnership::claim(&active).is_none());
        resume.send(()).unwrap();
        worker.join().unwrap();
        assert!(WorkerOwnership::claim(&active).is_some());
    }

    #[test]
    fn an_unwinding_owner_releases_its_claim_for_the_next_worker() {
        let active = AtomicBool::new(false);
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ownership = WorkerOwnership::claim(&active).unwrap();
            panic!("worker startup failed");
        }));
        assert!(result.is_err());
        let replacement = WorkerOwnership::claim(&active).unwrap();
        assert!(WorkerOwnership::claim(&active).is_none());
        drop(replacement);
        assert!(!active.load(Ordering::Acquire));
    }
}
