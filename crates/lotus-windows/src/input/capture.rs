use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::time::Instant;

use lotus_switcher::model::Direction;
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_MENU, VK_RCONTROL,
    VK_RMENU, VK_RSHIFT, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HHOOK, KBDLLHOOKSTRUCT, KillTimer, LLKHF_EXTENDED, MSG,
    PM_NOREMOVE, PeekMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WM_TIMER,
};

use super::health::{self, HEARTBEAT_INTERVAL_MS};
use super::mailbox::{self, CyclePush};
use super::state::{
    HookDecision, InputSequence, KeyEvent, PressedKeys, SequenceEffect,
    is_physical_keyboard_key, transition_from_message,
};
use super::{
    CapabilityReadiness, InputAction, InputConfig, InputError, NativeError, Shared, replay,
};
use crate::messages::{ALT_TAB_FALLBACK_REPLAY, INPUT_RESYNC};
use crate::responsiveness::{InputFailOpenReason, METRICS};

const SUPPRESS: LRESULT = LRESULT(1);

thread_local! {
    pub(super) static HOOK_STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

pub(super) struct HookState {
    pub(super) sequence: InputSequence,
    pub(super) sender: mpsc::SyncSender<InputAction>,
    pub(super) shared: Arc<Shared>,
    pub(super) ui_thread: u32,
    pub(super) alt_fallback: Option<lotus_core::input::AltTabReplay>,
}

struct OwnedHook(HHOOK);

impl Drop for OwnedHook {
    fn drop(&mut self) {
        unsafe {
            let _ = UnhookWindowsHookEx(self.0);
        }
    }
}

struct InputThreadCompletion<'a> {
    shared: &'a Shared,
    completion: &'a mpsc::SyncSender<()>,
}

impl Drop for InputThreadCompletion<'_> {
    fn drop(&mut self) {
        // Publish termination even if Rust unwinds outside the hook's panic guard.
        // Native resources declared after this guard are already released.
        self.shared.stopping.store(true, Ordering::Release);
        self.shared.fail_open.store(true, Ordering::Release);
        self.shared.worker_thread.store(0, Ordering::Release);
        let _ = self.completion.try_send(());
    }
}

pub(super) fn input_thread(
    config: InputConfig,
    sender: mpsc::SyncSender<InputAction>,
    ready: mpsc::SyncSender<Result<(), InputError>>,
    completion: &mpsc::SyncSender<()>,
    shared: &Arc<Shared>,
    ui_thread: u32,
) {
    let _completion = InputThreadCompletion { shared, completion };
    let mut message = MSG::default();
    let _ = unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_NOREMOVE) };
    let thread_id = unsafe { GetCurrentThreadId() };
    shared.worker_thread.store(thread_id, Ordering::Release);

    let hook = match install_hook() {
        Ok(hook) => hook,
        Err(error) => {
            let _ = ready.send(Err(error.into()));
            drop(ready);
            return;
        }
    };

    if shared.stopping.load(Ordering::Acquire) {
        return;
    }

    let initial_pressed = pressed_keys();
    HOOK_STATE.with(|slot| {
        *slot.borrow_mut() = Some(HookState {
            sequence: InputSequence::new(config, initial_pressed),
            sender,
            shared: Arc::clone(shared),
            ui_thread,
            alt_fallback: None,
        });
    });
    let watchdog = unsafe { SetTimer(None, 0, HEARTBEAT_INTERVAL_MS, None) };
    if watchdog == 0 {
        let error = windows::core::Error::from_thread();
        HOOK_STATE.with(|slot| *slot.borrow_mut() = None);
        drop(hook);
        let _ = ready.send(Err(InputError::Native(error.into())));
        return;
    }
    let _ = ready.send(Ok(()));
    drop(ready);

    loop {
        let result = unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0;
        if result < 0 {
            crate::diagnostics::record_error(
                "input.message_pump",
                &windows::core::Error::from_thread(),
            );
            break;
        }
        if result == 0 || shared.stopping.load(Ordering::Acquire) {
            break;
        }
        if message.message == ALT_TAB_FALLBACK_REPLAY {
            let _ = replay::flush_alt_tab_fallback();
        }
        if message.message == INPUT_RESYNC {
            health::resync_pressed_keys_if_requested();
        }
        if message.message == WM_TIMER && message.wParam.0 == watchdog {
            health::watchdog_tick();
        }
    }

    shared.stopping.store(true, Ordering::Release);
    let _ = health::enter_fail_open(shared, InputFailOpenReason::Shutdown);
    let _ = health::request_cleanup(shared);
    health::cleanup_input_state();
    let _ = replay::flush_alt_tab_fallback();
    replay::abort_alt_tab_fallback();
    let _ = unsafe { KillTimer(None, watchdog) };

    HOOK_STATE.with(|slot| *slot.borrow_mut() = None);
    drop(hook);
}

fn install_hook() -> Result<OwnedHook, NativeError> {
    let module = unsafe { GetModuleHandleW(None) }?;
    let hook = unsafe {
        SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(keyboard_hook),
            Some(HINSTANCE(module.0)),
            0,
        )
    }?;
    Ok(OwnedHook(hook))
}

unsafe extern "system" fn keyboard_hook(
    code: i32,
    message: WPARAM,
    data: LPARAM,
) -> LRESULT {
    let total_started = Instant::now();
    let lotus_started = Instant::now();
    let decision = if code < 0 || data.0 == 0 {
        HookOutcome::Pass
    } else if let Ok(result) = catch_unwind(AssertUnwindSafe(|| unsafe {
        keyboard_hook_inner(message, data)
    })) {
        result
    } else {
        HOOK_STATE.with(|slot| {
            if let Ok(state) = slot.try_borrow()
                && let Some(state) = state.as_ref()
            {
                let _ = health::enter_fail_open(&state.shared, InputFailOpenReason::Panic);
            }
        });
        HookOutcome::Pass
    };
    let result = match decision {
        HookOutcome::Pass => {
            METRICS.record_input_hook_lotus(lotus_started.elapsed());
            call_next(code, message, data)
        }
        HookOutcome::Suppress => {
            METRICS.record_input_hook_lotus(lotus_started.elapsed());
            SUPPRESS
        }
        HookOutcome::PassAfterCancellingStart(shared) => {
            METRICS.record_input_start_cancel_attempt();
            if replay::cancel_native_start() {
                METRICS.record_input_start_cancel_success();
            } else {
                METRICS.record_input_start_cancel_failure();
                let _ = health::enter_fail_open(&shared, InputFailOpenReason::WakeFailure);
            }
            METRICS.record_input_hook_lotus(lotus_started.elapsed());
            call_next(code, message, data)
        }
    };
    METRICS.record_input_callback();
    METRICS.record_input_hook_total(total_started.elapsed());
    result
}

enum HookOutcome {
    Pass,
    Suppress,
    PassAfterCancellingStart(Arc<Shared>),
}

unsafe fn keyboard_hook_inner(message: WPARAM, data: LPARAM) -> HookOutcome {
    let keyboard = unsafe { &*(data.0 as *const KBDLLHOOKSTRUCT) };
    let Ok(message_id) = u32::try_from(message.0) else {
        return HookOutcome::Pass;
    };
    let Some(transition) = transition_from_message(message_id) else {
        return HookOutcome::Pass;
    };
    let Some(key) = normalize_key(keyboard) else {
        return HOOK_STATE.with(|slot| {
            let mut state = slot.borrow_mut();
            let Some(state) = state.as_mut() else {
                return HookOutcome::Pass;
            };
            let _ = health::request_cleanup(&state.shared);
            let _ = state.sequence.invalidate();
            health::request_pressed_key_resync(&state.shared);
            HookOutcome::Pass
        });
    };
    let event = KeyEvent {
        key,
        transition,
        self_injected: keyboard.dwExtraInfo == replay::LOTUS_INPUT_MARKER,
    };

    HOOK_STATE.with(|slot| {
        let mut borrowed = slot.borrow_mut();
        let Some(state) = borrowed.as_mut() else {
            return HookOutcome::Pass;
        };
        if state.shared.fail_open.load(Ordering::Acquire)
            || health::heartbeat_stale(&state.shared)
        {
            state.sequence.capture_fail_open_event(event);
            let _ =
                health::enter_fail_open(&state.shared, InputFailOpenReason::HeartbeatStale);
            return HookOutcome::Pass;
        }
        if !health::cleanup_is_complete(&state.shared)
            || state
                .shared
                .pressed_resync_requested
                .load(Ordering::Acquire)
        {
            state.sequence.capture_fail_open_event(event);
            return HookOutcome::Pass;
        }
        if event.self_injected {
            return HookOutcome::Pass;
        }

        let readiness = CapabilityReadiness(state.shared.readiness.load(Ordering::Acquire));
        let (decision, win_disqualified) = state.sequence.transition(
            event,
            readiness.search_ready(),
            readiness.switcher_ready(),
        );
        if win_disqualified {
            METRICS.record_input_win_sequence_disqualified();
        }
        match decision {
            HookDecision::Pass => HookOutcome::Pass,
            HookDecision::Suppress => HookOutcome::Suppress,
            HookDecision::Effect(effect) => {
                if accept_effect(state, effect) {
                    HookOutcome::Suppress
                } else {
                    HookOutcome::Pass
                }
            }
            HookDecision::EffectAndPass(effect) => {
                let _ = accept_effect(state, effect);
                HookOutcome::Pass
            }
            HookDecision::EffectAndPassCancellingStart(effect) => {
                METRICS.record_input_win_bare_sequence();
                if accept_effect(state, effect) {
                    HookOutcome::PassAfterCancellingStart(Arc::clone(&state.shared))
                } else {
                    HookOutcome::Pass
                }
            }
        }
    })
}

fn accept_effect(state: &mut HookState, effect: SequenceEffect) -> bool {
    match effect {
        SequenceEffect::Action(action) => {
            let begin_sequence = match action {
                InputAction::AltTabBegin { sequence, .. } => Some(sequence),
                _ => None,
            };
            let accepted = mailbox::enqueue(state, mailbox::stamp_action(action));
            if !accepted && let Some(sequence) = begin_sequence {
                state.sequence.discard_pending_alt_tab_replay(sequence);
            }
            accepted
        }
        SequenceEffect::Cycle(direction) => {
            let sequence = state.sequence.active_sequence();
            let delta = if direction == Direction::Forward {
                1
            } else {
                -1
            };
            match mailbox::push_cycle(&state.shared, sequence, delta) {
                CyclePush::Coalesced => {
                    METRICS.record_input_action_coalesced();
                    true
                }
                CyclePush::Wake
                    if mailbox::enqueue(
                        state,
                        InputAction::AltTabCyclesPending { sequence },
                    ) =>
                {
                    true
                }
                CyclePush::Wake => {
                    mailbox::clear_cycles(&state.shared, sequence);
                    false
                }
                CyclePush::Exhausted => {
                    let _ = health::enter_fail_open(
                        &state.shared,
                        InputFailOpenReason::MailboxFull,
                    );
                    false
                }
            }
        }
    }
}

fn pressed_keys() -> PressedKeys {
    let mut pressed = PressedKeys::default();
    for key in 0_u16..=u16::from(u8::MAX) {
        pressed.set(key, unsafe { GetAsyncKeyState(i32::from(key)) } < 0);
    }
    pressed
}

fn normalize_key(keyboard: &KBDLLHOOKSTRUCT) -> Option<u16> {
    let key = u16::try_from(keyboard.vkCode).ok()?;
    let key = match key {
        key if key == VK_SHIFT.0 => match keyboard.scanCode {
            0x2A => VK_LSHIFT.0,
            0x36 => VK_RSHIFT.0,
            _ => return None,
        },
        key if key == VK_CONTROL.0 => {
            if keyboard.flags.contains(LLKHF_EXTENDED) {
                VK_RCONTROL.0
            } else {
                VK_LCONTROL.0
            }
        }
        key if key == VK_MENU.0 => {
            if keyboard.flags.contains(LLKHF_EXTENDED) {
                VK_RMENU.0
            } else {
                VK_LMENU.0
            }
        }
        key => key,
    };
    is_physical_keyboard_key(key).then_some(key)
}

pub(super) fn resync_pressed_keys() {
    let pressed = pressed_keys();
    HOOK_STATE.with(|slot| {
        if let Some(state) = slot.borrow_mut().as_mut() {
            state.sequence.resync_pressed_keys(pressed);
        }
    });
}

fn call_next(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    unsafe { CallNextHookEx(None, code, message, data) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unwinding_input_thread_publishes_termination_and_notifies_shutdown() {
        let shared = Shared::new();
        shared.worker_thread.store(42, Ordering::Release);
        let (completion, receiver) = mpsc::sync_channel(1);
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _completion = InputThreadCompletion {
                shared: &shared,
                completion: &completion,
            };
            panic!("input worker failed outside the native callback");
        }));
        assert!(result.is_err());
        assert!(shared.stopping.load(Ordering::Acquire));
        assert!(shared.fail_open.load(Ordering::Acquire));
        assert_eq!(shared.worker_thread.load(Ordering::Acquire), 0);
        assert_eq!(receiver.try_recv(), Ok(()));
        assert!(!super::super::claim_sequence(&shared, 1));
    }
}
