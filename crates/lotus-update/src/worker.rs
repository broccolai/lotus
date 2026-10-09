use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use lotus_core::settings::UpdateChannel;

use crate::{Release, StagedUpdate, UpdateError, UpdateStatus};

#[derive(Debug)]
pub enum UpdateResult {
    Checked(Result<UpdateStatus, UpdateError>),
    Staged(Result<StagedUpdate, UpdateError>),
}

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
        current_version: &'static str,
        channel: UpdateChannel,
        wake: impl FnOnce() + Send + 'static,
    ) -> io::Result<bool> {
        self.spawn(
            "lotus-update-check",
            move || crate::check(current_version, channel),
            UpdateResult::Checked,
            wake,
        )
    }

    pub fn start_download(
        &self,
        release: Release,
        wake: impl FnOnce() + Send + 'static,
    ) -> io::Result<bool> {
        self.spawn(
            "lotus-update-download",
            move || crate::stage(&release),
            UpdateResult::Staged,
            wake,
        )
    }

    pub fn drain(&self) -> impl Iterator<Item = UpdateResult> + '_ {
        self.results.try_iter().map(|completion| completion.result)
    }

    fn spawn<T: Send + 'static>(
        &self,
        name: &'static str,
        work: impl FnOnce() -> Result<T, UpdateError> + Send + 'static,
        wrap: fn(Result<T, UpdateError>) -> UpdateResult,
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
            .name(name.into())
            .spawn(move || {
                // Each operation owns its inputs; no partially unwound state is reused.
                let result = catch_unwind(AssertUnwindSafe(work))
                    .unwrap_or(Err(UpdateError::WorkerPanicked));
                if sender
                    .send(Completion {
                        result: wrap(result),
                        _lease: lease,
                    })
                    .is_ok()
                {
                    wake();
                }
            })?;
        Ok(true)
    }
}

impl Default for UpdateWorker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
