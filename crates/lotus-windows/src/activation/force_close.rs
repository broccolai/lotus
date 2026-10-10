use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;

use lotus_core::window::TrackedWindowKey;

use super::{ActivationCompletion, ActivationError};

const MAX_OUTSTANDING: usize = 64;
static WORKER: OnceLock<Arc<Shared>> = OnceLock::new();

pub struct ForceCloseFailure {
    pub window: TrackedWindowKey,
    pub error: ActivationError,
}

#[derive(Default)]
struct Requests {
    pending: VecDeque<TrackedWindowKey>,
    in_flight: Option<TrackedWindowKey>,
    failures: VecDeque<ForceCloseFailure>,
    running: bool,
}

#[derive(Default)]
struct Shared {
    requests: Mutex<Requests>,
    wake: Condvar,
}

pub(super) fn request(
    window: TrackedWindowKey,
) -> Result<ActivationCompletion, ActivationError> {
    super::existing_window(window)?;
    enqueue(WORKER.get_or_init(|| Arc::new(Shared::default())), window)
}

fn enqueue(
    shared: &Arc<Shared>,
    window: TrackedWindowKey,
) -> Result<ActivationCompletion, ActivationError> {
    let mut requests = shared
        .requests
        .lock()
        .map_err(|_| ActivationError::ForceCloseBusy)?;
    if requests.in_flight == Some(window) || requests.pending.contains(&window) {
        return Ok(ActivationCompletion::Requested);
    }
    if requests.pending.len()
        + requests.failures.len()
        + usize::from(requests.in_flight.is_some())
        >= MAX_OUTSTANDING
    {
        return Err(ActivationError::ForceCloseBusy);
    }
    if !requests.running {
        requests.running = true;
        let worker_shared = Arc::clone(shared);
        if let Err(error) = thread::Builder::new()
            .name("lotus-force-close".into())
            .spawn(move || run_worker(&worker_shared))
        {
            requests.running = false;
            return Err(ActivationError::ForceCloseWorker(error));
        }
    }
    requests.pending.push_back(window);
    shared.wake.notify_one();
    Ok(ActivationCompletion::Requested)
}

pub(super) fn pending() -> bool {
    WORKER.get().is_some_and(|shared| {
        shared.requests.lock().is_ok_and(|requests| {
            !requests.pending.is_empty()
                || requests.in_flight.is_some()
                || !requests.failures.is_empty()
        })
    })
}

pub(super) fn take_failures() -> Vec<ForceCloseFailure> {
    WORKER
        .get()
        .map_or_else(Vec::new, |shared| drain_failures(shared))
}

fn drain_failures(shared: &Shared) -> Vec<ForceCloseFailure> {
    shared.requests.lock().map_or_else(
        |_| Vec::new(),
        |mut requests| requests.failures.drain(..).collect(),
    )
}

struct WorkerLifetime<'a>(&'a Shared);

impl Drop for WorkerLifetime<'_> {
    fn drop(&mut self) {
        if let Ok(mut requests) = self.0.requests.lock() {
            requests.running = false;
            let abandoned = requests
                .in_flight
                .take()
                .into_iter()
                .chain(requests.pending.drain(..))
                .collect::<Vec<_>>();
            for window in abandoned {
                requests.failures.push_back(ForceCloseFailure {
                    window,
                    error: ActivationError::ForceCloseWorkerStopped,
                });
            }
        }
    }
}

fn run_worker(shared: &Shared) {
    let _lifetime = WorkerLifetime(shared);
    while let Some(window) = take_request(shared) {
        // Revalidate the incarnation on this worker immediately before EndTask;
        // an accepted request must never close a recycled HWND.
        let failure = match super::force_window_close_inner(window) {
            Ok(())
            | Err(
                ActivationError::MissingWindow(_)
                | ActivationError::RetiredWindow(_)
                | ActivationError::IdentityMismatch { .. },
            ) => None,
            Err(error) => Some(ForceCloseFailure { window, error }),
        };
        if let Ok(mut requests) = shared.requests.lock() {
            requests.in_flight = None;
            requests.failures.extend(failure);
        }
    }
}

fn take_request(shared: &Shared) -> Option<TrackedWindowKey> {
    let mut requests = shared.requests.lock().ok()?;
    loop {
        if let Some(window) = requests.pending.pop_front() {
            requests.in_flight = Some(window);
            return Some(window);
        }
        requests = shared.wake.wait(requests).ok()?;
    }
}
