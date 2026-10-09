mod capture;
#[cfg(test)]
mod decision_tests;
mod health;
mod mailbox;
mod ownership;
mod replay;
mod shutdown;
#[cfg(test)]
mod startup_tests;
mod state;

use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use thiserror::Error;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, WM_TIMER};

use crate::NativeError;
use crate::background_worker::BackgroundWorker;
use crate::messages::INPUT_WAKE;
use crate::responsiveness::InputFailOpenReason;

const START_TIMEOUT: Duration = Duration::from_secs(2);
const MAILBOX_CAPACITY: usize = 64;

pub use lotus_core::input::{InputAction, InputConfig};

pub struct InputActionBatch {
    actions: Vec<InputAction>,
    cancelled_sequence: Option<u64>,
    shared: Arc<Shared>,
}

impl InputActionBatch {
    pub fn actions(&self) -> impl Iterator<Item = InputAction> + '_ {
        self.actions.iter().copied()
    }

    pub const fn cancelled_sequence(&self) -> Option<u64> {
        self.cancelled_sequence
    }

    pub fn take_alt_tab_cycles(&self, sequence: u64) -> i32 {
        mailbox::take_cycles(&self.shared, sequence)
    }

    pub fn claim(&self, sequence: u64) -> bool {
        claim_sequence(&self.shared, sequence)
    }

    /// Validate before fallible preparation, without acknowledging consumption.
    pub fn is_current(&self, sequence: u64) -> bool {
        sequence_is_current(&self.shared, &lock_decision(&self.shared), sequence)
    }

    pub fn reject(&self, sequence: u64) {
        reject_sequence(&self.shared, sequence);
    }
}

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
        let shared = Arc::new(Shared::new());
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
    pub fn poll_startup(&mut self) -> Result<(), InputError> {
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
        if result.is_err() {
            self.request_stop();
        }
        result
    }

    pub fn is_started(&self) -> bool {
        self.ready.is_none() && !self.shared.stopping.load(Ordering::Acquire)
    }

    pub fn is_worker_finished(&self) -> bool {
        !self.worker.is_running()
    }

    pub fn request_stop(&self) {
        shutdown::request_controller_stop(&self.shared);
    }

    pub fn drain_action_batch(&self) -> InputActionBatch {
        let mut actions = self.receiver.try_iter().collect::<Vec<_>>();
        self.shared.wake_pending.store(false, Ordering::Release);
        actions.extend(self.receiver.try_iter());
        mailbox::subtract_depth(&self.shared.mailbox_depth, actions.len());
        let cancelled_sequence = self.take_cancelled_sequence();

        InputActionBatch {
            actions,
            cancelled_sequence,
            shared: Arc::clone(&self.shared),
        }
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

    pub fn set_capability_readiness(&self, search_ready: bool, switcher_ready: bool) {
        if !self.is_started() {
            return;
        }
        let readiness = CapabilityReadiness::new(search_ready, switcher_ready);
        let previous = self.shared.readiness.swap(readiness.0, Ordering::AcqRel);
        let previous = CapabilityReadiness(previous);
        if (previous.search_ready() && !search_ready)
            || (previous.switcher_ready() && !switcher_ready)
        {
            let _ = health::request_cleanup(&self.shared);
        }
    }

    pub fn is_healthy(&self) -> bool {
        self.is_started()
            && self.worker_is_running()
            && !self.shared.fail_open.load(Ordering::Acquire)
    }

    fn worker_is_running(&self) -> bool {
        !self.shared.stopping.load(Ordering::Acquire) && self.worker.is_running()
    }

    fn take_cancelled_sequence(&self) -> Option<u64> {
        let sequence = self.shared.cancelled_sequence.swap(0, Ordering::AcqRel);
        (sequence != 0).then_some(sequence)
    }
}

pub fn capture_age(captured_at: u64) -> Duration {
    Duration::from_millis(health::tick_count().saturating_sub(captured_at))
}

fn claim_sequence(shared: &Shared, sequence: u64) -> bool {
    let mut decision = lock_decision(shared);
    if !sequence_is_current(shared, &decision, sequence) {
        return false;
    }
    decision.claimed_sequence = decision.claimed_sequence.max(sequence);
    true
}

fn sequence_is_current(shared: &Shared, decision: &DecisionState, sequence: u64) -> bool {
    !shared.stopping.load(Ordering::Acquire)
        && !shared.fail_open.load(Ordering::Acquire)
        && health::cleanup_is_complete(shared)
        && sequence >= decision.invalid_before
}

fn reject_sequence(shared: &Shared, sequence: u64) {
    let mut decision = lock_decision(shared);
    decision.invalid_before = decision.invalid_before.max(sequence.saturating_add(1));
    decision.rejected_sequence = decision.rejected_sequence.max(sequence);
    drop(decision);
    let _ = health::enter_fail_open(shared, InputFailOpenReason::RejectedSequence);
    let _ = health::request_cleanup_for_sequence(shared, sequence);
}

impl Drop for InputController {
    fn drop(&mut self) {
        self.worker.shutdown();
    }
}

pub const fn is_input_wake(message: u32) -> bool {
    message == INPUT_WAKE
}

/// Owns heartbeat timers on the UI thread that creates and dispatches them.
pub struct UiHeartbeatTimer {
    timer: Option<usize>,
    interval_ms: u32,
    next_deadline: Option<Instant>,
    transition_interval_ms: Option<u32>,
    _thread: PhantomData<Rc<()>>,
}

impl UiHeartbeatTimer {
    pub fn start(
        input_enabled: bool,
        maintenance_required: bool,
        auto_hide_enabled: bool,
    ) -> Result<Self, NativeError> {
        let interval_ms = heartbeat_interval(
            input_enabled,
            maintenance_required,
            auto_hide_enabled,
            None,
        );
        let timer = start_heartbeat_timer(interval_ms)?;
        Ok(Self {
            timer,
            interval_ms,
            next_deadline: heartbeat_deadline(interval_ms),
            transition_interval_ms: None,
            _thread: PhantomData,
        })
    }

    pub fn matches(&self, message: u32, parameter: usize) -> bool {
        message == WM_TIMER && self.timer == Some(parameter)
    }

    pub fn due(&self) -> bool {
        self.next_deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
    }

    pub fn acknowledge(&mut self) {
        self.next_deadline = heartbeat_deadline(self.interval_ms);
    }

    pub fn set_modes(
        &mut self,
        input_enabled: bool,
        maintenance_required: bool,
        auto_hide_enabled: bool,
    ) -> Result<(), NativeError> {
        let interval_ms = heartbeat_interval(
            input_enabled,
            maintenance_required,
            auto_hide_enabled,
            self.transition_interval_ms,
        );
        self.set_interval(interval_ms)
    }

    fn set_interval(&mut self, interval_ms: u32) -> Result<(), NativeError> {
        if interval_ms == self.interval_ms {
            return Ok(());
        }

        // Create the replacement before retiring the working timer. A failed
        // allocation must not leave input supervision without its heartbeat.
        let replacement = start_heartbeat_timer(interval_ms)?;
        if let Some(timer) = self.timer.take() {
            let _ = unsafe { KillTimer(None, timer) };
        }
        self.timer = replacement;
        self.interval_ms = interval_ms;
        self.next_deadline = heartbeat_deadline(interval_ms);
        Ok(())
    }

    pub fn set_transition_active(
        &mut self,
        input_enabled: bool,
        maintenance_required: bool,
        auto_hide_enabled: bool,
        interval_ms: Option<u32>,
    ) -> Result<(), NativeError> {
        let interval = heartbeat_interval(
            input_enabled,
            maintenance_required,
            auto_hide_enabled,
            interval_ms,
        );
        self.set_interval(interval)?;
        self.transition_interval_ms = interval_ms;
        Ok(())
    }
}

impl Drop for UiHeartbeatTimer {
    fn drop(&mut self) {
        if let Some(timer) = self.timer {
            let _ = unsafe { KillTimer(None, timer) };
        }
    }
}

const MAINTENANCE_HEARTBEAT_INTERVAL_MS: u32 = 1_000;

const fn heartbeat_interval(
    input_enabled: bool,
    maintenance_required: bool,
    auto_hide_enabled: bool,
    transition_interval_ms: Option<u32>,
) -> u32 {
    if let Some(interval) = transition_interval_ms {
        interval
    } else if input_enabled || auto_hide_enabled {
        health::HEARTBEAT_INTERVAL_MS
    } else if maintenance_required {
        MAINTENANCE_HEARTBEAT_INTERVAL_MS
    } else {
        0
    }
}

fn start_heartbeat_timer(interval_ms: u32) -> Result<Option<usize>, NativeError> {
    if interval_ms == 0 {
        return Ok(None);
    }
    let timer = unsafe { SetTimer(None, 0, interval_ms, None) };
    if timer == 0 {
        return Err(windows::core::Error::from_thread().into());
    }
    Ok(Some(timer))
}

fn heartbeat_deadline(interval_ms: u32) -> Option<Instant> {
    (interval_ms != 0)
        .then(|| Instant::now() + Duration::from_millis(u64::from(interval_ms)))
}

pub(super) struct Shared {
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
    fn new() -> Self {
        Self {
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

#[derive(Clone, Copy)]
pub(super) struct CapabilityReadiness(u8);

impl CapabilityReadiness {
    const SEARCH: u8 = 1;
    const SWITCHER: u8 = 1 << 1;

    const fn new(search_ready: bool, switcher_ready: bool) -> Self {
        Self(
            (if search_ready {
                Self::SEARCH
            } else {
                0
            }) | if switcher_ready {
                Self::SWITCHER
            } else {
                0
            },
        )
    }

    pub(super) fn search_ready(self) -> bool {
        self.0 & Self::SEARCH != 0
    }

    pub(super) fn switcher_ready(self) -> bool {
        self.0 & Self::SWITCHER != 0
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
