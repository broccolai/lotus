use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;

use super::{ActivationError, LaunchRequest};

const MAX_OUTSTANDING: usize = 64;
static WORKER: OnceLock<Arc<Shared>> = OnceLock::new();

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct LaunchTicket(u64);

pub struct LaunchCompletion {
    pub ticket: LaunchTicket,
    pub result: Result<(), ActivationError>,
}

struct Job {
    ticket: LaunchTicket,
    request: LaunchRequest,
}

#[derive(Default)]
struct Requests {
    next_ticket: u64,
    pending: VecDeque<Job>,
    in_flight: Option<LaunchTicket>,
    completed: VecDeque<LaunchCompletion>,
    running: bool,
}

#[derive(Default)]
struct Shared {
    requests: Mutex<Requests>,
    wake: Condvar,
}

pub(super) fn request(request: LaunchRequest) -> Result<LaunchTicket, ActivationError> {
    enqueue(WORKER.get_or_init(|| Arc::new(Shared::default())), request)
}

fn enqueue(
    shared: &Arc<Shared>,
    request: LaunchRequest,
) -> Result<LaunchTicket, ActivationError> {
    let mut requests = shared
        .requests
        .lock()
        .map_err(|_| ActivationError::LaunchBusy)?;
    let outstanding = requests.pending.len()
        + requests.completed.len()
        + usize::from(requests.in_flight.is_some());
    if outstanding >= MAX_OUTSTANDING {
        return Err(ActivationError::LaunchBusy);
    }
    let next = requests
        .next_ticket
        .checked_add(1)
        .ok_or(ActivationError::LaunchBusy)?;
    if !requests.running {
        requests.running = true;
        let worker_shared = Arc::clone(shared);
        if let Err(error) = thread::Builder::new()
            .name("lotus-shell-launch".into())
            .spawn(move || run_worker(&worker_shared))
        {
            requests.running = false;
            return Err(ActivationError::LaunchWorker(error));
        }
    }
    requests.next_ticket = next;
    let ticket = LaunchTicket(next);
    requests.pending.push_back(Job { ticket, request });
    shared.wake.notify_one();
    Ok(ticket)
}

pub(super) fn pending() -> bool {
    WORKER.get().is_some_and(|shared| {
        shared.requests.lock().is_ok_and(|requests| {
            !requests.pending.is_empty()
                || requests.in_flight.is_some()
                || !requests.completed.is_empty()
        })
    })
}

pub(super) fn take_completions() -> Vec<LaunchCompletion> {
    WORKER
        .get()
        .map_or_else(Vec::new, |shared| drain_completions(shared))
}

fn drain_completions(shared: &Shared) -> Vec<LaunchCompletion> {
    shared.requests.lock().map_or_else(
        |_| Vec::new(),
        |mut requests| requests.completed.drain(..).collect(),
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
                .chain(requests.pending.drain(..).map(|job| job.ticket))
                .collect::<Vec<_>>();
            for ticket in abandoned {
                requests.completed.push_back(LaunchCompletion {
                    ticket,
                    result: Err(ActivationError::LaunchWorkerStopped),
                });
            }
        }
    }
}

fn run_worker(shared: &Shared) {
    let _lifetime = WorkerLifetime(shared);
    while let Some(job) = take_request(shared) {
        let result = super::launch_request(job.request);
        if let Ok(mut requests) = shared.requests.lock() {
            requests.in_flight = None;
            requests.completed.push_back(LaunchCompletion {
                ticket: job.ticket,
                result,
            });
        }
    }
}

fn take_request(shared: &Shared) -> Option<Job> {
    let mut requests = shared.requests.lock().ok()?;
    loop {
        if let Some(job) = requests.pending.pop_front() {
            requests.in_flight = Some(job.ticket);
            return Some(job);
        }
        requests = shared.wake.wait(requests).ok()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy_worker() -> Arc<Shared> {
        Arc::new(Shared {
            requests: Mutex::new(Requests {
                running: true,
                ..Requests::default()
            }),
            wake: Condvar::new(),
        })
    }

    fn request() -> LaunchRequest {
        LaunchRequest {
            target: "app.exe".into(),
            arguments: Some("--profile work".into()),
        }
    }

    #[test]
    fn repeated_launches_have_distinct_tickets_and_preserve_their_arguments() {
        let shared = busy_worker();
        let first = enqueue(&shared, request()).unwrap();
        let second = enqueue(&shared, request()).unwrap();
        assert_ne!(first, second);
        let job = take_request(&shared).unwrap();
        assert_eq!(job.ticket, first);
        assert_eq!(job.request, request());
        assert!(shared.requests.try_lock().is_ok());
        assert_eq!(take_request(&shared).unwrap().ticket, second);
    }

    #[test]
    fn undrained_completions_keep_the_outstanding_budget_bounded() {
        let shared = busy_worker();
        for _ in 0..MAX_OUTSTANDING {
            enqueue(&shared, request()).unwrap();
        }
        let job = take_request(&shared).unwrap();
        {
            let mut requests = shared.requests.lock().unwrap();
            requests.in_flight = None;
            requests.completed.push_back(LaunchCompletion {
                ticket: job.ticket,
                result: Ok(()),
            });
        }
        assert!(matches!(
            enqueue(&shared, request()),
            Err(ActivationError::LaunchBusy)
        ));
        assert_eq!(drain_completions(&shared).len(), 1);
        enqueue(&shared, request()).unwrap();
    }

    #[test]
    fn unexpected_worker_exit_completes_every_accepted_request_as_failed() {
        let shared = busy_worker();
        let first = enqueue(&shared, request()).unwrap();
        let second = enqueue(&shared, request()).unwrap();
        take_request(&shared).unwrap();
        drop(WorkerLifetime(&shared));
        let completed = drain_completions(&shared);
        assert_eq!(
            completed.iter().map(|c| c.ticket).collect::<Vec<_>>(),
            [first, second]
        );
        assert!(
            completed
                .iter()
                .all(|c| matches!(c.result, Err(ActivationError::LaunchWorkerStopped)))
        );
        assert!(!shared.requests.lock().unwrap().running);
    }
}
