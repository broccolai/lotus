use std::mem::size_of;
use std::sync::atomic::Ordering;

use lotus_core::input::{REPLAY_BATCH_CAPACITY, ReplayKey};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;

use super::capture::HOOK_STATE;
use super::health;
use super::state::Transition;
use crate::messages::ALT_TAB_FALLBACK_REPLAY;
use crate::responsiveness::{InputFailOpenReason, METRICS};

pub(super) const LOTUS_INPUT_MARKER: usize = 0x4C4F_5455;
const SILENT_START_CANCELLATION_KEY: u16 = 0xE8;

pub(super) fn queue_alt_tab_fallback(thread_id: u32) -> bool {
    if thread_id == 0 {
        return false;
    }
    unsafe { PostThreadMessageW(thread_id, ALT_TAB_FALLBACK_REPLAY, WPARAM(0), LPARAM(0)) }
        .is_ok()
}

pub(super) fn flush_alt_tab_fallback() -> bool {
    HOOK_STATE.with(|slot| {
        let mut borrowed = slot.borrow_mut();
        let Some(state) = borrowed.as_mut() else {
            return true;
        };
        let shared = std::sync::Arc::clone(&state.shared);
        let requested = shared.cleanup_requested_epoch.load(Ordering::Acquire);
        let Some(replay) = state.alt_fallback.as_mut() else {
            health::mark_cleanup_complete(&shared, requested);
            return true;
        };
        replay.refresh_modifiers(state.sequence.pressed_keys());
        let keys = replay.pending_keys();
        // SendInput can reenter the hook; never hold the thread-local borrow across it.
        drop(borrowed);
        let expected = keys.iter().flatten().count();
        let delivered = send_keys(&keys);
        let mut borrowed = slot.borrow_mut();
        let Some(state) = borrowed.as_mut() else {
            return false;
        };
        let Some(replay) = state.alt_fallback.as_mut() else {
            return false;
        };
        replay.acknowledge(delivered);
        if replay.is_complete() {
            state.alt_fallback = None;
            health::mark_cleanup_complete(&shared, requested);
        } else if delivered < expected {
            METRICS.record_input_replay_failure();
            let _ = health::enter_fail_open(&shared, InputFailOpenReason::WakeFailure);
        } else if !shared.stopping.load(Ordering::Acquire) {
            // A bounded batch yields to the hook's message loop. If posting fails,
            // the watchdog will schedule another attempt while cleanup is pending.
            let _ = queue_alt_tab_fallback(shared.worker_thread.load(Ordering::Acquire));
        }
        delivered == expected
    })
}

pub(super) fn abort_alt_tab_fallback() {
    let keys = HOOK_STATE.with(|slot| {
        let mut borrowed = slot.borrow_mut();
        let state = borrowed.as_mut()?;
        let replay = state.alt_fallback.take()?;
        Some(replay.abort_keys(state.sequence.pressed_keys()))
    });
    if let Some(keys) = keys {
        let expected = keys.iter().flatten().count();
        let delivered = send_keys(&keys);
        if delivered < expected {
            // Teardown is bounded even if input injection is blocked. Retry only
            // the remaining releases, never the already completed window cycles.
            let remaining = keys.into_iter().flatten().skip(delivered);
            let mut keys = [None; REPLAY_BATCH_CAPACITY];
            for (slot, key) in keys.iter_mut().zip(remaining) {
                *slot = Some(key);
            }
            if send_keys(&keys) < expected - delivered {
                METRICS.record_input_replay_failure();
            }
        }
    }
}

fn send_keys(keys: &[Option<ReplayKey>]) -> usize {
    let mut inputs = [empty_input(); REPLAY_BATCH_CAPACITY];
    let count = keys
        .iter()
        .flatten()
        .enumerate()
        .map(|(index, key)| {
            inputs[index] = input_from_replay_key(*key);
            index + 1
        })
        .last()
        .unwrap_or_default();
    if count == 0 {
        return 0;
    }
    let inserted = unsafe {
        SendInput(
            &inputs[..count],
            i32::try_from(size_of::<INPUT>()).unwrap_or_default(),
        )
    };
    usize::try_from(inserted).unwrap_or_default().min(count)
}

fn empty_input() -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT::default(),
        },
    }
}

fn input_from_replay_key(key: ReplayKey) -> INPUT {
    let mut flags = if key.key == 0xA5 {
        KEYEVENTF_EXTENDEDKEY
    } else {
        KEYBD_EVENT_FLAGS::default()
    };
    if key.transition == Transition::Up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(key.key),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: LOTUS_INPUT_MARKER,
            },
        },
    }
}

pub(super) fn cancel_native_start() -> bool {
    let keys = [
        Some(ReplayKey {
            key: SILENT_START_CANCELLATION_KEY,
            transition: Transition::Down,
        }),
        Some(ReplayKey {
            key: SILENT_START_CANCELLATION_KEY,
            transition: Transition::Up,
        }),
    ];
    let inserted = send_keys(&keys);
    if inserted == 2 {
        return true;
    }
    if inserted == 1 {
        let _ = send_keys(&keys[1..]);
    }
    false
}
