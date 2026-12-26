mod capture;
mod delivery;
mod health;
mod mailbox;
mod ownership;
mod replay;
mod shutdown;
mod state;

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use thiserror::Error;
use windows::Win32::System::Threading::GetCurrentThreadId;

use crate::NativeError;
use crate::desktop::host::start_route::switch::SwitchHandoff;
use crate::diagnostics::responsiveness::InputFailOpenReason;
use crate::system::background_worker::BackgroundWorker;

const START_TIMEOUT: Duration = Duration::from_secs(2);
const MAILBOX_CAPACITY: usize = 64;

pub use delivery::{InputActionBatch, InputDelivery, PendingShortcut};
use lotus_core::input::InputAction;
pub use lotus_core::input::InputConfig;

#[derive(Debug, Error)]
pub enum InputError {
    #[error(transparent)]
    Native(#[from] NativeError),
    #[error("Lotus input thread did not start")]
    StartTimeout,
    #[error("Lotus input thread stopped during startup")]
    StartStopped,
    #[error("The previous Lotus input worker is still retiring")]
    WorkerRetiring,
    #[error("Lotus could not create its input thread: {0}")]
    Thread(#[from] std::io::Error),
}

pub struct InputController {
    receiver: mpsc::Receiver<InputAction>,
    shared: Arc<Shared>,
    ready: Option<mpsc::Receiver<Result<(), InputError>>>,
    start_deadline: Instant,
    worker: BackgroundWorker,
}

impl InputController {
    /// Dispatch startup; capabilities stay disabled until `poll_startup` succeeds.
    pub fn start(config: InputConfig) -> Result<Self, InputError> {
        if !config.windows_key_search && !config.custom_alt_tab {
            return Err(InputError::StartStopped);
        }
        let ownership =
            ownership::WorkerOwnership::acquire().ok_or(InputError::WorkerRetiring)?;

        let (sender, receiver) = mpsc::sync_channel(MAILBOX_CAPACITY);
        let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
        let shared = Arc::new(Shared::new(config));
        // A previous worker may have returned control to the native switcher
        // while Alt remains held. Recovery waits for that session to finish.
        shared.fail_open.store(true, Ordering::Release);
        let worker_shared = Arc::clone(&shared);
        let ui_thread = unsafe { GetCurrentThreadId() };
        let thread =
            thread::Builder::new()
                .name("lotus-input".into())
                .spawn(move || {
                    let _ownership = ownership;
                    capture::input_thread(
                        config,
                        sender,
                        ready_sender,
                        &worker_shared,
                        ui_thread,
                    );
                })?;
        let stop_shared = Arc::clone(&shared);
        Ok(Self {
            receiver,
            shared,
            ready: Some(ready_receiver),
            start_deadline: Instant::now() + START_TIMEOUT,
            worker: BackgroundWorker::new(thread, move || {
                shutdown::request_controller_stop(&stop_shared);
            }),
        })
    }

    /// Poll startup on the UI thread without waiting for native hook operations.
    pub fn poll_startup(&mut self, surfaces: InputReadiness) -> Result<(), InputError> {
        let Some(ready) = &self.ready else {
            return Ok(());
        };
        let result = match ready.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) if Instant::now() < self.start_deadline => {
                return Ok(());
            }
            Err(mpsc::TryRecvError::Empty) => Err(InputError::StartTimeout),
            Err(mpsc::TryRecvError::Disconnected) => Err(InputError::StartStopped),
        };
        self.ready = None;
        match result {
            Ok(()) => self.set_capability_readiness(surfaces),
            Err(_) => self.request_stop(),
        }
        result
    }

    fn is_started(&self) -> bool {
        self.ready.is_none() && !self.shared.stopping.load(Ordering::Acquire)
    }

    pub fn is_worker_finished(&self) -> bool {
        !self.worker.is_running()
    }

    pub fn request_stop(&mut self) {
        shutdown::request_controller_stop(&self.shared);
        // An intentional reconfiguration during startup is not a startup failure.
        self.ready = None;
    }

    pub fn drain_action_batch(&self) -> Option<InputActionBatch> {
        // Re-arm before sampling depth. Later arrivals post a new wake and
        // must pass their own foreground-grant check on the next drain.
        self.shared.wake_pending.swap(false, Ordering::AcqRel);
        let depth = self.shared.mailbox_depth.load(Ordering::Acquire);
        if depth != 0
            && !self.shared.fail_open.load(Ordering::Acquire)
            && self.shared.handoff.waiting()
        {
            return None;
        }
        // Fail-open cleanup can still publish a dismissal to a started worker.
        self.is_started()
            .then(|| InputActionBatch::drain(&self.receiver, &self.shared, depth))
    }

    pub fn heartbeat(&self) {
        if !self.worker_is_running() {
            return;
        }
        self.shared
            .heartbeat
            .store(health::tick_count(), Ordering::Release);
        health::try_recover_from_fail_open(&self.shared);
    }

    pub fn set_capability_readiness(&self, ready: InputReadiness) {
        if !self.is_started() {
            return;
        }

        let bits = ready.bits();
        let previous = self.shared.readiness.swap(bits, Ordering::AcqRel);
        if previous & !bits != 0 {
            let _ = health::request_cleanup(&self.shared);
        }
    }

    pub fn is_healthy(&self) -> bool {
        self.is_started()
            && self.worker_is_running()
            && !self.shared.fail_open.load(Ordering::Acquire)
            && health::cleanup_is_complete(&self.shared)
            && !self.shared.pressed_resync_requested.load(Ordering::Acquire)
    }

    fn worker_is_running(&self) -> bool {
        !self.shared.stopping.load(Ordering::Acquire) && self.worker.is_running()
    }
}

impl Drop for InputController {
    fn drop(&mut self) {
        self.worker.shutdown();
    }
}

pub(super) struct Shared {
    handoff: SwitchHandoff,
    heartbeat: AtomicU64,
    fail_open: AtomicBool,
    stopping: AtomicBool,
    wake_pending: AtomicBool,
    mailbox_depth: AtomicU32,
    cycle_slots: [AtomicU64; 2],
    cleanup_requested_epoch: AtomicU64,
    cleanup_completed_epoch: AtomicU64,
    cancelled_sequence: AtomicU64,
    cleanup_sequence: AtomicU64,
    decision: Mutex<DecisionState>,
    healthy_heartbeats: AtomicU32,
    worker_thread: AtomicU32,
    pressed_resync_requested: AtomicBool,
    readiness: AtomicU8,
}

impl Shared {
    fn new(config: InputConfig) -> Self {
        Self {
            handoff: SwitchHandoff::new(config),
            heartbeat: AtomicU64::new(health::tick_count()),
            fail_open: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            wake_pending: AtomicBool::new(false),
            mailbox_depth: AtomicU32::new(0),
            cycle_slots: std::array::from_fn(|_| AtomicU64::new(0)),
            cleanup_requested_epoch: AtomicU64::new(0),
            cleanup_completed_epoch: AtomicU64::new(0),
            cancelled_sequence: AtomicU64::new(0),
            cleanup_sequence: AtomicU64::new(0),
            decision: Mutex::new(DecisionState::default()),
            healthy_heartbeats: AtomicU32::new(0),
            worker_thread: AtomicU32::new(0),
            pressed_resync_requested: AtomicBool::new(false),
            readiness: AtomicU8::new(0),
        }
    }
}

/// Only successfully rendered surfaces may take over their native shortcuts.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InputReadiness {
    pub search: bool,
    pub switcher: bool,
}

impl InputReadiness {
    fn bits(self) -> u8 {
        u8::from(self.search) | (u8::from(self.switcher) << 1)
    }

    const fn from_bits(bits: u8) -> Self {
        Self {
            search: bits & 1 != 0,
            switcher: bits & 2 != 0,
        }
    }
}

#[derive(Default)]
pub(super) struct DecisionState {
    invalid_before: u64,
    claimed_sequence: u64,
    rejected_sequence: u64,
}

pub(super) fn lock_decision(shared: &Shared) -> std::sync::MutexGuard<'_, DecisionState> {
    match shared.decision.lock() {
        Ok(decision) => decision,
        Err(poisoned) => {
            let _ = health::enter_fail_open(shared, InputFailOpenReason::Panic);
            poisoned.into_inner()
        }
    }
}
