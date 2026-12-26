use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use lotus_core::window::WindowId;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MOVESIZEEND, OBJID_WINDOW, PostThreadMessageW, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS,
};
use windows::core::Error;

use crate::NativeError;
use crate::diagnostics::responsiveness::METRICS;
pub(super) use crate::window::messages::WINDOW_TRACKER_REFRESH as REFRESH_MESSAGE;

pub(super) const REFRESH_DELAY_MS: u32 = 120;
pub(super) const RECONCILE_INTERVAL_MS: u32 = 1_000;
pub(super) const SHUTDOWN_MESSAGE: u32 = REFRESH_MESSAGE + 1;
pub(super) const IMMEDIATE_RECONCILE_MESSAGE: u32 = REFRESH_MESSAGE + 2;

const TRACKED_EVENTS: [u32; 7] = [
    EVENT_SYSTEM_MOVESIZEEND,
    EVENT_SYSTEM_FOREGROUND,
    EVENT_OBJECT_DESTROY,
    EVENT_OBJECT_SHOW,
    EVENT_OBJECT_HIDE,
    EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_OBJECT_NAMECHANGE,
];

static CALLBACK_THREAD: AtomicU32 = AtomicU32::new(0);
// A second HWND or any structural request promotes the whole debounce batch.
const FULL_REFRESH: u64 = u64::MAX;
static PENDING_REFRESH: AtomicU64 = AtomicU64::new(0);
static CALLBACKS_ACTIVE: AtomicBool = AtomicBool::new(false);

pub(super) fn claim_callback_thread(thread_id: u32) -> bool {
    CALLBACK_THREAD
        .compare_exchange(0, thread_id, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

pub(super) fn callback_thread() -> u32 {
    CALLBACK_THREAD.load(Ordering::Acquire)
}

pub(super) fn activate_callbacks() {
    CALLBACKS_ACTIVE.store(true, Ordering::Release);
}

pub(super) fn release_callback_thread(thread_id: u32) {
    if CALLBACK_THREAD.load(Ordering::Acquire) != thread_id {
        return;
    }
    // Keep the claim until shared callback state is retired. A replacement
    // must not have its freshly initialized state cleared by this owner.
    CALLBACKS_ACTIVE.store(false, Ordering::Release);
    PENDING_REFRESH.store(0, Ordering::Release);
    let _ =
        CALLBACK_THREAD.compare_exchange(thread_id, 0, Ordering::AcqRel, Ordering::Acquire);
}

pub(super) fn take_refresh_target() -> Option<WindowId> {
    match PENDING_REFRESH.swap(0, Ordering::AcqRel) {
        0 | FULL_REFRESH => None,
        address => Some(WindowId::new(address)),
    }
}

pub(super) fn request_immediate_reconcile() {
    let thread_id = callback_thread();
    if thread_id != 0 {
        let _ = unsafe {
            PostThreadMessageW(thread_id, IMMEDIATE_RECONCILE_MESSAGE, WPARAM(0), LPARAM(0))
        };
    }
}

pub(super) fn install_hooks() -> Result<Vec<OwnedWinEventHook>, NativeError> {
    TRACKED_EVENTS
        .into_iter()
        .map(OwnedWinEventHook::install)
        .collect()
}

pub(super) struct OwnedWinEventHook(HWINEVENTHOOK);

impl OwnedWinEventHook {
    fn install(event: u32) -> Result<Self, NativeError> {
        let hook = unsafe {
            SetWinEventHook(
                event,
                event,
                None,
                Some(win_event_callback),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };

        if hook.is_invalid() {
            Err(Error::from_thread().into())
        } else {
            Ok(Self(hook))
        }
    }
}

impl Drop for OwnedWinEventHook {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

unsafe extern "system" fn win_event_callback(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object_id: i32,
    child_id: i32,
    _event_thread: u32,
    event_time: u32,
) {
    if !CALLBACKS_ACTIVE.load(Ordering::Acquire)
        || hwnd.0.is_null()
        || (event != EVENT_SYSTEM_FOREGROUND && object_id != OBJID_WINDOW.0)
    {
        return;
    }

    if event == EVENT_SYSTEM_MOVESIZEEND {
        let time = generation_tick(event_time, unsafe { GetTickCount64() });
        if let Ok(id) = u64::try_from(hwnd.0.addr())
            && let Ok(mut registry) = super::TRACKED_WINDOWS.lock()
            && let Some(entry) = registry.windows.get_mut(&WindowId::new(id))
            && time >= entry.observed_at
        {
            entry.moved = true;
            drop(registry);
            super::request_button_sync();
        }
        return;
    }

    if event == EVENT_OBJECT_DESTROY && child_id == 0 {
        record_retirement(hwnd, event_time);
    }

    if child_id == 0
        && matches!(event, EVENT_OBJECT_LOCATIONCHANGE | EVENT_OBJECT_NAMECHANGE)
    {
        queue_refresh(u64::try_from(hwnd.0.addr()).unwrap_or(FULL_REFRESH));
    } else {
        request_refresh();
    }
}

pub(crate) fn request_refresh() {
    queue_refresh(FULL_REFRESH);
}

fn queue_refresh(target: u64) {
    if !CALLBACKS_ACTIVE.load(Ordering::Acquire) {
        return;
    }
    let previous = PENDING_REFRESH.update(Ordering::AcqRel, Ordering::Acquire, |pending| {
        if pending == 0 || pending == target {
            target
        } else {
            FULL_REFRESH
        }
    });
    if previous != 0 {
        METRICS.record_tracker_refresh_request(true);
        return;
    }
    METRICS.record_tracker_refresh_request(false);

    let thread_id = callback_thread();
    if thread_id == 0
        || unsafe { PostThreadMessageW(thread_id, REFRESH_MESSAGE, WPARAM(0), LPARAM(0)) }
            .is_err()
    {
        PENDING_REFRESH.store(0, Ordering::Release);
    }
}

// Out-of-context hooks run on the installing worker. A reentrant destroy
// during enumeration can invalidate a candidate before it even has a key.
thread_local! {
    static DESTROY_SEQUENCE: Cell<u64> = const { Cell::new(0) };
}

pub(super) fn destroy_sequence() -> u64 {
    DESTROY_SEQUENCE.get()
}

// WinEvent supplies only the low DWORD of the generation tick. Resolve it
// against delivery time, not the first observation of a potentially weeks-old
// task. A queued event from just before wrap still predates a new occupant.
fn generation_tick(event_time: u32, now: u64) -> u64 {
    let age = now.wrapping_sub(u64::from(event_time)) & u64::from(u32::MAX);
    now.saturating_sub(age)
}

fn record_retirement(hwnd: HWND, event_time: u32) {
    let Ok(address) = u64::try_from(hwnd.0.addr()) else {
        return;
    };
    let event_time = generation_tick(event_time, unsafe { GetTickCount64() });
    DESTROY_SEQUENCE.set(destroy_sequence().wrapping_add(1));
    // Only ordinary Rust data is accessed under this lock. Never call USER
    // or COM while holding it. A burst of unrelated child-window destroys
    // must not retire every task or reset their button activity.
    if let Ok(mut registry) = super::TRACKED_WINDOWS.lock() {
        registry.retire_destroyed(WindowId::new(address), event_time);
    }
}
