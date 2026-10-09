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

#[cfg(test)]
mod tests {
    use lotus_core::window::WindowId;

    use super::*;

    fn key(id: u64) -> TrackedWindowKey {
        TrackedWindowKey {
            id: WindowId::new(id),
            process_id: 100,
            incarnation: 1,
        }
    }

    fn busy_worker() -> Arc<Shared> {
        Arc::new(Shared {
            requests: Mutex::new(Requests {
                running: true,
                ..Requests::default()
            }),
            wake: Condvar::new(),
        })
    }

    #[test]
    fn duplicate_requests_share_the_queued_or_in_flight_operation() {
        let shared = busy_worker();
        enqueue(&shared, key(1)).unwrap();
        enqueue(&shared, key(1)).unwrap();
        enqueue(&shared, key(2)).unwrap();
        assert_eq!(take_request(&shared), Some(key(1)));
        enqueue(&shared, key(1)).unwrap();
        assert_eq!(take_request(&shared), Some(key(2)));
        assert!(shared.requests.lock().unwrap().pending.is_empty());
    }

    #[test]
    fn a_stalled_foreign_call_cannot_grow_the_queue_past_its_budget() {
        let shared = busy_worker();
        for id in 1..=MAX_OUTSTANDING as u64 {
            enqueue(&shared, key(id)).unwrap();
        }
        assert!(matches!(
            enqueue(&shared, key(100)),
            Err(ActivationError::ForceCloseBusy)
        ));
        enqueue(&shared, key(1)).unwrap();
        assert_eq!(
            shared.requests.lock().unwrap().pending.len(),
            MAX_OUTSTANDING
        );
    }

    #[test]
    fn foreign_work_retains_one_owner_without_holding_the_request_mutex() {
        let shared = busy_worker();
        enqueue(&shared, key(1)).unwrap();
        assert_eq!(take_request(&shared), Some(key(1)));
        assert!(shared.requests.try_lock().is_ok());
        assert!(shared.requests.lock().unwrap().running);
        let lifetime = WorkerLifetime(&shared);
        enqueue(&shared, key(2)).unwrap();
        drop(lifetime);
        let requests = shared.requests.lock().unwrap();
        assert!(!requests.running);
        assert!(requests.in_flight.is_none());
        assert!(requests.pending.is_empty());
        assert_eq!(
            requests
                .failures
                .iter()
                .map(|failure| failure.window)
                .collect::<Vec<_>>(),
            [key(1), key(2)]
        );
    }

    #[test]
    fn undrained_failures_keep_the_outstanding_budget_bounded() {
        let shared = busy_worker();
        for id in 1..=MAX_OUTSTANDING as u64 {
            enqueue(&shared, key(id)).unwrap();
        }
        let window = take_request(&shared).unwrap();
        {
            let mut requests = shared.requests.lock().unwrap();
            requests.in_flight = None;
            requests.failures.push_back(ForceCloseFailure {
                window,
                error: ActivationError::ForceCloseDenied(window.id),
            });
        }
        assert!(matches!(
            enqueue(&shared, key(100)),
            Err(ActivationError::ForceCloseBusy)
        ));
        let failures = drain_failures(&shared);
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].window, key(1));
        enqueue(&shared, key(100)).unwrap();
    }
}
