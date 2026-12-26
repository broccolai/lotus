use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use lotus_core::settings::UpdateChannel;

use crate::{UpdateError, UpdateStatus};

pub type UpdateResult = Result<UpdateStatus, UpdateError>;

/// Serializes update operations until their completion is consumed by the owner.
pub struct UpdateWorker {
    working: Arc<AtomicBool>,
    results: Receiver<Completion>,
    sender: Sender<Completion>,
}

struct Completion {
    result: UpdateResult,
    _lease: WorkLease,
}

/// Travels with the work and its result, including thread and channel failures.
struct WorkLease(Arc<AtomicBool>);

impl Drop for WorkLease {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl UpdateWorker {
    #[must_use]
    pub fn new() -> Self {
        let (sender, results) = mpsc::channel();
        Self {
            working: Arc::new(AtomicBool::new(false)),
            results,
            sender,
        }
    }

    pub fn start_check(
        &self,
        current_version: String,
        supervisor: Option<String>,
        channel: UpdateChannel,
        plan: impl FnOnce(&mut crate::Release) + Send + 'static,
        wake: impl FnOnce() + Send + 'static,
    ) -> io::Result<bool> {
        if self
            .working
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Ok(false);
        }
        let lease = WorkLease(Arc::clone(&self.working));
        let sender = self.sender.clone();
        std::thread::Builder::new()
            .name("lotus-update-check".into())
            .spawn(move || {
                // Each operation owns its inputs; no partially unwound state is reused.
                let result = catch_unwind(AssertUnwindSafe(|| {
                    let mut status =
                        crate::check(&current_version, supervisor.as_deref(), channel)?;
                    if let UpdateStatus::Available { release, .. } = &mut status {
                        plan(release);
                    }
                    Ok(status)
                }))
                .unwrap_or(Err(UpdateError::WorkerPanicked));
                if sender
                    .send(Completion {
                        result,
                        _lease: lease,
                    })
                    .is_ok()
                {
                    wake();
                }
            })?;
        Ok(true)
    }

    pub fn drain(&self) -> impl Iterator<Item = UpdateResult> + '_ {
        self.results.try_iter().map(|completion| completion.result)
    }
}

impl Default for UpdateWorker {
    fn default() -> Self {
        Self::new()
    }
}
