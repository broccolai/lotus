//! Interactive requests are never queued behind an unrelated shell handler.
//! Bound both native concurrency and undelivered replies. The sign-in batch
//! has its own workers and cannot exhaust these slots.
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use lotus_core::application::normalized_launch_target;

use super::{ActivationError, LaunchRequest};

const MAX_OUTSTANDING: usize = 64;
static REQUESTS: Mutex<Requests> = Mutex::new(Requests {
    next: 0,
    active: Vec::new(),
    completed: Vec::new(),
});

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct LaunchTicket(u64);

pub struct LaunchCompletion {
    pub ticket: LaunchTicket,
    /// Success means Windows accepted the dispatch. The app may still be starting.
    pub result: Result<(), ActivationError>,
}

#[derive(PartialEq, Eq)]
struct Invocation {
    target: String,
    arguments: Option<String>,
}

impl Invocation {
    fn of(request: &LaunchRequest) -> Self {
        // Match catalog path spelling without resolving files on the input thread.
        // URI payloads and the caller's exact argument text can distinguish launches.
        Self {
            target: normalized_launch_target(&request.target)
                .expect("launch requests have a nonempty target"),
            arguments: request.arguments.clone(),
        }
    }
}

struct Requests {
    next: u64,
    active: Vec<(LaunchTicket, Invocation)>,
    completed: Vec<LaunchCompletion>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Protocol,
    Control,
    Application,
}

impl Kind {
    fn of(target: &str) -> Self {
        if target
            .split_once(':')
            .is_some_and(|(scheme, _)| scheme.len() > 1)
        {
            return Self::Protocol;
        }
        let name = target.rsplit(['\\', '/']).next().unwrap_or(target);
        if [
            "control.exe",
            "sndvol.exe",
            "SnippingTool.exe",
            "rundll32.exe",
        ]
        .iter()
        .any(|file| name.eq_ignore_ascii_case(file))
        {
            Self::Control
        } else {
            Self::Application
        }
    }

    fn limit(self) -> usize {
        match self {
            Self::Protocol | Self::Control => 3,
            Self::Application => 6,
        }
    }
}

pub(super) fn request(request: LaunchRequest) -> Result<LaunchTicket, ActivationError> {
    let invocation = Invocation::of(&request);
    let mut state = REQUESTS.lock().map_err(|_| ActivationError::LaunchBusy)?;
    if let Some((ticket, _)) = state.active.iter().find(|(_, item)| *item == invocation) {
        return Ok(*ticket);
    }
    let kind = Kind::of(&request.target);
    if state.active.len() + state.completed.len() >= MAX_OUTSTANDING
        || state
            .active
            .iter()
            .filter(|(_, item)| Kind::of(&item.target) == kind)
            .count()
            >= kind.limit()
    {
        return Err(ActivationError::LaunchBusy);
    }
    state.next = state
        .next
        .checked_add(1)
        .ok_or(ActivationError::LaunchBusy)?;
    let ticket = LaunchTicket(state.next);
    // Publish the slot under the same lock used by completion, even when
    // Windows returns before spawn does. Spawn failure reserves no slot.
    thread::Builder::new()
        .name("lotus-shell-launch".into())
        .spawn(move || run(ticket, request))
        .map_err(ActivationError::LaunchWorker)?;
    state.active.push((ticket, invocation));
    Ok(ticket)
}

fn run(ticket: LaunchTicket, request: LaunchRequest) {
    let started = Instant::now();
    let result = std::panic::catch_unwind(|| super::launch_request(request))
        .unwrap_or(Err(ActivationError::LaunchWorkerStopped));
    if started.elapsed() >= Duration::from_secs(2) {
        crate::diagnostics::record_diagnostic(
            "activation.slow_launch",
            &format!(
                "elapsed_ms={} success={}",
                started.elapsed().as_millis(),
                result.is_ok()
            ),
        );
    }
    if let Ok(mut state) = REQUESTS.lock() {
        state.active.retain(|(id, _)| *id != ticket);
        state.completed.push(LaunchCompletion { ticket, result });
    }
}

pub(super) fn pending() -> bool {
    REQUESTS
        .lock()
        .is_ok_and(|state| !state.active.is_empty() || !state.completed.is_empty())
}

pub(super) fn take_completions() -> Vec<LaunchCompletion> {
    REQUESTS.lock().map_or_else(
        |_| Vec::new(),
        |mut state| std::mem::take(&mut state.completed),
    )
}
