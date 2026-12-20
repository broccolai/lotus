use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::core::Error;

use super::{
    PublishedSnapshot, SharedState, WindowTracker, request_worker_stop, run_worker,
};
use crate::NativeError;
use crate::system::background_worker::BackgroundWorker;

const START_TIMEOUT: Duration = Duration::from_secs(2);
const RESTART_DELAY: Duration = Duration::from_secs(5);

pub(super) struct WorkerStartup {
    receiver: mpsc::Receiver<Result<PublishedSnapshot, String>>,
    deadline: Instant,
}

struct WorkerDispatch {
    shared: Arc<SharedState>,
    worker: BackgroundWorker,
    startup: WorkerStartup,
}

impl WindowTracker {
    pub fn start(mode: crate::system::startup::StartupMode) -> Result<Self, NativeError> {
        let (own_process_id, ui_thread) =
            unsafe { (GetCurrentProcessId(), GetCurrentThreadId()) };
        let dispatch = dispatch_worker(
            own_process_id,
            ui_thread,
            mode,
            PublishedSnapshot::default(),
        )?;
        match dispatch.startup.receiver.recv_timeout(START_TIMEOUT) {
            Ok(Ok(_)) => {}
            Ok(Err(message)) => return Err(Error::new(E_FAIL, message).into()),
            Err(_) => {
                return Err(Error::new(E_FAIL, "Lotus window tracker did not start").into());
            }
        }
        let snapshot = {
            let latest = dispatch.shared.latest.lock().map_err(|_| {
                Error::new(E_FAIL, "Lotus window tracker state is unavailable")
            })?;
            // Startup builds the window list directly. Leave the first foreground
            // observation for the dock and switcher once both exist.
            dispatch
                .shared
                .snapshot_pending
                .store(latest.foreground_revision != 0, AtomicOrdering::Release);
            latest.clone()
        };
        Ok(Self {
            shared: dispatch.shared,
            worker: dispatch.worker,
            startup: None,
            next_worker_start: Instant::now() + RESTART_DELAY,
            mode,
            windows: snapshot.windows,
            own_process_id,
            fullscreen_window: snapshot.fullscreen_window,
            window_revision: snapshot.window_revision,
            foreground_revision: 0,
            presentation_revision: 0,
        })
    }

    /// Recover finished workers while retaining an unfinished callback owner.
    pub fn maintain(&mut self) -> bool {
        let changed = self.poll_startup();
        if self.worker_is_running() || Instant::now() < self.next_worker_start {
            return changed;
        }
        self.next_worker_start = Instant::now() + RESTART_DELAY;
        let initial = replacement_snapshot(self.window_revision, self.foreground_revision);
        match dispatch_worker(
            self.own_process_id,
            self.shared.ui_thread,
            self.mode,
            initial,
        ) {
            Ok(dispatch) => {
                self.shared = dispatch.shared;
                self.worker = dispatch.worker;
                self.startup = Some(dispatch.startup);
                true
            }
            Err(error) => {
                crate::diagnostics::record_error("window_tracker.restart", &error);
                changed
            }
        }
    }

    fn poll_startup(&mut self) -> bool {
        let Some(startup) = &self.startup else {
            return false;
        };
        let result = match startup.receiver.try_recv() {
            Ok(result) => result.map(|_| ()),
            Err(mpsc::TryRecvError::Empty) if Instant::now() < startup.deadline => {
                return false;
            }
            Err(mpsc::TryRecvError::Empty) => {
                Err("Lotus window tracker did not start".into())
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Lotus window tracker stopped during startup".into())
            }
        };
        self.startup = None;
        if let Err(message) = result {
            stop_worker(&self.shared);
            crate::diagnostics::record_error(
                "window_tracker.restart_startup",
                &Error::new(E_FAIL, message),
            );
        }
        true
    }

    pub(super) fn worker_is_running(&self) -> bool {
        self.worker.is_running()
    }
}

fn dispatch_worker(
    own_process_id: u32,
    ui_thread: u32,
    mode: crate::system::startup::StartupMode,
    initial: PublishedSnapshot,
) -> Result<WorkerDispatch, NativeError> {
    let shared = Arc::new(SharedState {
        latest: Mutex::new(initial.clone()),
        ui_thread,
        worker_thread: std::sync::atomic::AtomicU32::new(0),
        snapshot_pending: AtomicBool::new(true),
        running: AtomicBool::new(true),
    });
    let (sender, receiver) = mpsc::sync_channel(1);
    let worker_shared = Arc::clone(&shared);
    let worker = thread::Builder::new()
        .name("lotus-window-tracker".to_owned())
        .spawn(move || {
            run_worker(
                own_process_id,
                worker_shared,
                sender,
                mode.allows_shell_integration(),
                initial,
            );
        })
        .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
    let stop_shared = Arc::clone(&shared);
    Ok(WorkerDispatch {
        shared,
        worker: BackgroundWorker::new(worker, move || stop_worker(&stop_shared)),
        startup: WorkerStartup {
            receiver,
            deadline: Instant::now() + START_TIMEOUT,
        },
    })
}

fn stop_worker(shared: &SharedState) {
    shared.running.store(false, AtomicOrdering::Release);
    request_worker_stop(shared);
}

fn replacement_snapshot(
    window_revision: u64,
    foreground_revision: u64,
) -> PublishedSnapshot {
    PublishedSnapshot {
        windows: Arc::from([]),
        fullscreen_window: None,
        window_revision: window_revision.wrapping_add(1),
        foreground_revision: foreground_revision.wrapping_add(1),
    }
}
