mod discovery;
mod input;
mod placement;
mod worker;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use thiserror::Error;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_A, VK_LWIN,
    VK_N, VK_RETURN,
};

use self::placement::PlacementOutcome;
use self::worker::{TrayCoordinator, TrayCoordinatorState};
use crate::WindowHandle;
use crate::responsiveness::{FlyoutPhaseMetrics, METRICS};
use crate::shell_bridge::ShellBridgeLease;

const VK_B: VIRTUAL_KEY = VIRTUAL_KEY(b'B' as u16);
const TRAY_FOCUS_TIMEOUT: Duration = Duration::from_millis(240);
const WORKER_ERROR_INTERVAL_MILLISECONDS: u64 = 1_000;

static LAST_WORKER_ERROR_MILLISECONDS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum TrayError {
    #[error("Windows accepted only {inserted} of {expected} shell-flyout key events")]
    InputIncomplete { inserted: u32, expected: u32 },

    #[error("the shell-flyout placement worker is unavailable")]
    WorkerUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayIntegrationHealth {
    Healthy,
    Degraded,
}

pub fn open_overflow(owner: WindowHandle) -> Result<(), TrayError> {
    open_overflow_with_anchor(owner, None)
}

pub fn open_overflow_at(owner: WindowHandle, screen_x: i32) -> Result<(), TrayError> {
    open_overflow_with_anchor(owner, Some(screen_x))
}

fn open_overflow_with_anchor(
    owner: WindowHandle,
    screen_x: Option<i32>,
) -> Result<(), TrayError> {
    submit(TrayRequest::Overflow {
        owner: owner.raw().0.addr(),
        screen_x,
        submitted: Instant::now(),
        epoch: 0,
    })
}

pub fn open_quick_settings(owner: WindowHandle) -> Result<bool, TrayError> {
    open_windows_11_panel(owner, None, VK_A)
}

pub fn open_quick_settings_at(
    owner: WindowHandle,
    screen_x: i32,
) -> Result<bool, TrayError> {
    open_windows_11_panel(owner, Some(screen_x), VK_A)
}

pub fn open_calendar(owner: WindowHandle) -> Result<bool, TrayError> {
    open_windows_11_panel(owner, None, VK_N)
}

pub fn open_calendar_at(owner: WindowHandle, screen_x: i32) -> Result<bool, TrayError> {
    open_windows_11_panel(owner, Some(screen_x), VK_N)
}

fn open_windows_11_panel(
    owner: WindowHandle,
    screen_x: Option<i32>,
    key_code: VIRTUAL_KEY,
) -> Result<bool, TrayError> {
    if !discovery::supports_windows_11_panels() {
        return Ok(false);
    }

    submit(TrayRequest::Panel {
        owner: owner.raw().0.addr(),
        key_code,
        screen_x,
        submitted: Instant::now(),
        epoch: 0,
    })
    .map(|()| true)
}

fn submit(request: TrayRequest) -> Result<(), TrayError> {
    coordinator().submit(request)
}

pub fn recover() -> TrayIntegrationHealth {
    coordinator().recover()
}

pub fn current_health() -> Option<TrayIntegrationHealth> {
    COORDINATOR.get().map(TrayCoordinator::health)
}

#[derive(Clone, Copy)]
enum TrayRequest {
    Overflow {
        owner: usize,
        screen_x: Option<i32>,
        submitted: Instant,
        epoch: u64,
    },
    Panel {
        owner: usize,
        key_code: VIRTUAL_KEY,
        screen_x: Option<i32>,
        submitted: Instant,
        epoch: u64,
    },
}

static COORDINATOR: OnceLock<TrayCoordinator> = OnceLock::new();

fn coordinator() -> &'static TrayCoordinator {
    COORDINATOR.get_or_init(TrayCoordinator::new)
}

impl TrayRequest {
    const fn with_epoch(self, epoch: u64) -> Self {
        match self {
            Self::Overflow {
                owner,
                screen_x,
                submitted,
                ..
            } => Self::Overflow {
                owner,
                screen_x,
                submitted,
                epoch,
            },
            Self::Panel {
                owner,
                key_code,
                screen_x,
                submitted,
                ..
            } => Self::Panel {
                owner,
                key_code,
                screen_x,
                submitted,
                epoch,
            },
        }
    }

    const fn epoch(self) -> u64 {
        match self {
            Self::Overflow { epoch, .. } | Self::Panel { epoch, .. } => epoch,
        }
    }
}

fn process_request(state: &TrayCoordinatorState, request: TrayRequest) {
    let worker_started = Instant::now();
    let submitted = match request {
        TrayRequest::Overflow { submitted, .. } | TrayRequest::Panel { submitted, .. } => {
            submitted
        }
    };
    let owner = match request {
        TrayRequest::Overflow { owner, .. } | TrayRequest::Panel { owner, .. } => owner,
    };
    let anchor = state
        .with_current(request.epoch(), || {
            discovery::window_anchor(HWND(std::ptr::with_exposed_provenance_mut(owner)))
        })
        .flatten();
    let Some(anchor) = anchor else {
        record_flyout_phases(
            worker_started,
            submitted,
            PlacementOutcome::cancelled(Duration::ZERO),
        );
        return;
    };
    let key_code = match request {
        TrayRequest::Overflow { .. } => VK_B,
        TrayRequest::Panel { key_code, .. } => key_code,
    };
    let input_result = state.with_current(request.epoch(), || {
        input::send(&[
            input::key(VK_LWIN, KEYEVENTF_EXTENDEDKEY),
            input::key(key_code, KEYBD_EVENT_FLAGS::default()),
            input::key(key_code, KEYEVENTF_KEYUP),
            input::key(VK_LWIN, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
        ])
    });
    if let Some(Err(error)) = &input_result {
        log_worker_error(error);
    }
    if !matches!(input_result, Some(Ok(()))) {
        record_flyout_phases(
            worker_started,
            submitted,
            PlacementOutcome::cancelled(Duration::ZERO),
        );
        return;
    }
    let outcome = match request {
        TrayRequest::Overflow { screen_x, .. } => {
            process_overflow(state, request.epoch(), screen_x, anchor)
        }
        TrayRequest::Panel {
            owner, screen_x, ..
        } => process_panel(state, request.epoch(), owner, screen_x, anchor),
    };
    record_flyout_phases(worker_started, submitted, outcome);
}

fn process_overflow(
    state: &TrayCoordinatorState,
    epoch: u64,
    screen_x: Option<i32>,
    anchor: (i32, i32),
) -> PlacementOutcome {
    let settle_started = Instant::now();
    loop {
        if !state.is_current(epoch) || settle_started.elapsed() >= TRAY_FOCUS_TIMEOUT {
            return PlacementOutcome::cancelled(settle_started.elapsed());
        }
        if discovery::find_overflow().is_some() {
            break;
        }
        if discovery::tray_has_focus() {
            let result = state
                .with_current(epoch, || {
                    discovery::tray_has_focus().then(|| {
                        input::send(&[
                            input::key(VK_RETURN, KEYBD_EVENT_FLAGS::default()),
                            input::key(VK_RETURN, KEYEVENTF_KEYUP),
                        ])
                    })
                })
                .flatten();
            match result {
                Some(Ok(())) => break,
                Some(Err(error)) => {
                    log_worker_error(&error);
                    return PlacementOutcome::cancelled(settle_started.elapsed());
                }
                None => return PlacementOutcome::cancelled(settle_started.elapsed()),
            }
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    let settled = settle_started.elapsed();
    let mut outcome = placement::place_flyout(
        placement::PlacementRequest {
            screen_x,
            anchor_x: anchor.0,
            anchor_y: anchor.1,
            bridge: None,
            bridge_setup: Duration::ZERO,
        },
        discovery::find_overflow,
        || state.is_current(epoch),
        |window, x, y| {
            state
                .with_current(epoch, || placement::set_window_position(window, x, y))
                .unwrap_or(false)
        },
        |_bridge, _x, _y| false,
    );
    outcome.discovery_wait = outcome.discovery_wait.saturating_add(settled);
    outcome
}

fn process_panel(
    state: &TrayCoordinatorState,
    epoch: u64,
    owner: usize,
    screen_x: Option<i32>,
    anchor: (i32, i32),
) -> PlacementOutcome {
    let owner = HWND(std::ptr::with_exposed_provenance_mut(owner));
    let bridge_started = Instant::now();
    let bridge_window = discovery::find_shell_bridge_window();
    let bridge = bridge_window.and_then(|window| {
        state
            .with_current(epoch, || ShellBridgeLease::attach(window, owner))
            .flatten()
    });
    placement::place_flyout(
        placement::PlacementRequest {
            screen_x,
            anchor_x: anchor.0,
            anchor_y: anchor.1,
            bridge: bridge.as_ref(),
            bridge_setup: bridge_started.elapsed(),
        },
        discovery::find_shell_panel,
        || state.is_current(epoch),
        |window, x, y| {
            state
                .with_current(epoch, || placement::set_window_position(window, x, y))
                .unwrap_or(false)
        },
        |bridge, x, y| {
            state
                .with_current(epoch, || bridge.configure(x, y))
                .unwrap_or(false)
        },
    )
}

fn record_flyout_phases(
    worker_started: Instant,
    submitted: Instant,
    outcome: PlacementOutcome,
) {
    METRICS.record_flyout_phases(FlyoutPhaseMetrics {
        worker_start: worker_started.duration_since(submitted),
        discovery_wait: outcome.discovery_wait,
        bridge_configuration: outcome.bridge_configuration,
        positioning: outcome.positioning,
        total: submitted.elapsed(),
        timeout: outcome.timed_out,
        success: outcome.success,
    });
}

fn log_worker_error(error: &dyn std::fmt::Display) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis().min(u128::from(u64::MAX)))
                .unwrap_or(u64::MAX)
        });
    let previous = LAST_WORKER_ERROR_MILLISECONDS.load(Ordering::Relaxed);
    if now.saturating_sub(previous) < WORKER_ERROR_INTERVAL_MILLISECONDS
        || LAST_WORKER_ERROR_MILLISECONDS
            .compare_exchange(previous, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
    {
        return;
    }
    crate::diagnostics::record_message("tray worker", &error.to_string());
}
