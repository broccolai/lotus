use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, CoCreateInstance,
};
use windows::Win32::UI::Shell::{IShellDispatch4, Shell};
use windows::core::Error;

use super::ShowDesktopError;
use crate::launch::ComApartment;

static WORKER: OnceLock<Arc<Shared>> = OnceLock::new();

#[derive(Default)]
struct Requests {
    pending: bool,
    running: bool,
    accepting: bool,
}

#[derive(Default)]
struct Shared {
    requests: Mutex<Requests>,
    wake: Condvar,
}

pub(super) fn request_toggle() -> Result<(), ShowDesktopError> {
    request(WORKER.get_or_init(|| Arc::new(Shared::default())))
}

fn request(shared: &Arc<Shared>) -> Result<(), ShowDesktopError> {
    let mut requests = shared
        .requests
        .lock()
        .map_err(|_| ShowDesktopError::WorkerUnavailable)?;
    if requests.running && !requests.accepting {
        return Err(ShowDesktopError::WorkerUnavailable);
    }
    if !requests.running {
        requests.running = true;
        requests.accepting = true;
        let worker_shared = Arc::clone(shared);
        if let Err(error) = thread::Builder::new()
            .name("lotus-show-desktop".into())
            .spawn(move || run_worker(&worker_shared))
        {
            requests.running = false;
            requests.accepting = false;
            return Err(error.into());
        }
    }
    // Two queued toggles cancel each other. A stalled shell cannot grow a queue.
    requests.pending = !requests.pending;
    shared.wake.notify_one();
    Ok(())
}

struct WorkerLifetime<'a>(&'a Shared);

impl Drop for WorkerLifetime<'_> {
    fn drop(&mut self) {
        // Declared before COM fields, so replacement waits for their cleanup too.
        if let Ok(mut requests) = self.0.requests.lock() {
            requests.running = false;
            requests.accepting = false;
            requests.pending = false;
        }
    }
}

fn run_worker(shared: &Shared) {
    let _lifetime = WorkerLifetime(shared);
    let Some(_apartment) = ComApartment::enter() else {
        retire_requests(
            shared,
            &Error::new(E_FAIL, "Could not initialize desktop COM"),
        );
        return;
    };
    let shell = match unsafe {
        CoCreateInstance::<_, IShellDispatch4>(
            &Shell,
            None,
            CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER,
        )
    } {
        Ok(shell) => shell,
        Err(error) => {
            retire_requests(shared, &error);
            return;
        }
    };
    while take_toggle(shared) {
        if let Err(error) = unsafe { shell.ToggleDesktop() } {
            // Explorer may have retired this COM object. The next click can
            // recreate it once the current apartment has completely returned.
            retire_requests(shared, &error);
            return;
        }
    }
}

fn take_toggle(shared: &Shared) -> bool {
    let Ok(mut requests) = shared.requests.lock() else {
        return false;
    };
    while !requests.pending {
        requests = match shared.wake.wait(requests) {
            Ok(requests) => requests,
            Err(_) => return false,
        };
    }
    requests.pending = false;
    true
}

fn retire_requests(shared: &Shared, error: &Error) {
    if let Ok(mut requests) = shared.requests.lock() {
        requests.accepting = false;
        requests.pending = false;
    }
    crate::diagnostics::record_error("desktop.toggle", error);
}
