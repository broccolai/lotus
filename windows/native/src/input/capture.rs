use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::time::Instant;

use lotus_core::input::{CycleDirection, Transition, key};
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

use super::mailbox::{self, CyclePush};
use super::state::{
    HookDecision, InputSequence, KeyEvent, PressedKeys, SequenceEffect,
    is_physical_keyboard_key, transition_from_message,
};
use super::{
    InputAction, InputConfig, InputError, InputReadiness, NativeError, Shared, health,
    replay,
};
use crate::desktop::host::start_route;
use crate::diagnostics::responsiveness::{InputFailOpenReason, METRICS};
use crate::system::heartbeat::INPUT_HEARTBEAT_MS;
use crate::window::messages::{ALT_TAB_FALLBACK_REPLAY, DESKTOP_ALT_TAB, INPUT_RESYNC};

const SUPPRESS: LRESULT = LRESULT(1);

thread_local! {
    pub(super) static HOOK_STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

pub(super) struct HookState {
    standalone: bool,
    native_tab_down: bool,
    desktop_sequence: Option<u64>,
    pub(super) sequence: InputSequence,
    pub(super) sender: mpsc::SyncSender<InputAction>,
    pub(super) shared: Arc<Shared>,
    pub(super) ui_thread: u32,
    pub(super) alt_fallback: Option<lotus_core::input::AltTabReplay>,
    pub(super) alt_delivery: Option<lotus_core::input::AltTabReplayBatch>,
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
}

impl Drop for InputThreadCompletion<'_> {
    fn drop(&mut self) {
        // Publish termination even if Rust unwinds outside the hook's panic guard.
        // Native resources declared after this guard are already released.
        self.shared.stopping.store(true, Ordering::Release);
        self.shared.fail_open.store(true, Ordering::Release);
        self.shared.handoff.listen(false);
        self.shared.handoff.clear();
        self.shared.worker_thread.store(0, Ordering::Release);
    }
}

pub(super) fn input_thread(
    config: InputConfig,
    sender: mpsc::SyncSender<InputAction>,
    ready: mpsc::SyncSender<Result<(), InputError>>,
    shared: &Arc<Shared>,
    ui_thread: u32,
) {
    let _completion = InputThreadCompletion { shared };
    let mut message = MSG::default();
    let _ = unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_NOREMOVE) };
    let thread_id = unsafe { GetCurrentThreadId() };
    shared.worker_thread.store(thread_id, Ordering::Release);

    let mut tap_lease = start_route::configure(config);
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
            native_tab_down: false,
            desktop_sequence: None,
            standalone: std::env::args_os().any(|arg| arg == "--standalone-shell")
                && crate::desktop::host::Supervisor::inherited()
                    .is_some_and(|s| s.active_sign_in()),
            sequence: InputSequence::new(config, initial_pressed),
            sender,
            shared: Arc::clone(shared),
            ui_thread,
            alt_fallback: None,
            alt_delivery: None,
        });
    });
    let watchdog = unsafe { SetTimer(None, 0, INPUT_HEARTBEAT_MS, None) };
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
            shared.handoff.listen(false);
            let _ = replay::flush_alt_tab_fallback();
        }
        if message.message == DESKTOP_ALT_TAB && switch_ready(shared) {
            desktop_hotkey(&message);
        }
        if message.message == INPUT_RESYNC {
            health::resync_pressed_keys_if_requested();
        }
        if message.message == WM_TIMER && message.wParam.0 == watchdog {
            health::watchdog_tick();
            shared.handoff.listen(switch_ready(shared));
            finish_desktop_tap();
            if let Some(lease) = &mut tap_lease {
                let ready =
                    InputReadiness::from_bits(shared.readiness.load(Ordering::Acquire));
                if !lease.refresh(ready.search && !shared.fail_open.load(Ordering::Acquire))
                {
                    // Restart the worker if it cannot publish dock readiness.
                    break;
                }
            }
        }
    }

    shared.handoff.listen(false);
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

fn switch_ready(shared: &Shared) -> bool {
    InputReadiness::from_bits(shared.readiness.load(Ordering::Acquire)).switcher
        && !shared.fail_open.load(Ordering::Acquire)
        && !health::heartbeat_stale(shared)
        && health::cleanup_is_complete(shared)
        && !shared.pressed_resync_requested.load(Ordering::Acquire)
}

fn desktop_hotkey(message: &MSG) {
    let direction = match message.wParam.0 {
        1 => CycleDirection::Forward,
        5 => CycleDirection::Reverse,
        _ => return,
    };
    let Ok(time) = u32::try_from(message.lParam.0) else {
        return;
    };
    if !start_route::switch::fresh_hotkey(time) {
        return;
    }
    HOOK_STATE.with(|slot| {
        let mut state = slot.borrow_mut();
        let Some(state) = state.as_mut() else {
            return;
        };
        if !state.standalone
            || !state.shared.handoff.listening()
            || state.shared.handoff.waiting()
        {
            return;
        }
        let down = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) < 0 };
        if let Some(effect) = state.sequence.desktop_alt_tab(direction, down)
            && accept_effect(state, effect)
        {
            state.native_tab_down = false;
            state.desktop_sequence = Some(state.sequence.active_sequence());
        }
    });
    finish_desktop_tap();
}

// Alt may already be up by the time the registered hotkey is dispatched.
// If release also misses the hook, check it on the existing watchdog tick.
fn finish_desktop_tap() {
    HOOK_STATE.with(|slot| {
        let mut state = slot.borrow_mut();
        let Some(state) = state.as_mut() else {
            return;
        };
        let Some(sequence) = state.desktop_sequence else {
            return;
        };
        if state.sequence.active_sequence() == sequence && switch_ready(&state.shared) {
            if unsafe { GetAsyncKeyState(i32::from(VK_MENU.0)) } < 0 {
                return;
            }
            if let Some(commit) = state.sequence.commit_alt_tab() {
                let _ = accept_effect(state, commit);
            }
        }
        state.desktop_sequence = None;
    });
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
    };
    METRICS.record_input_callback();
    METRICS.record_input_hook_total(total_started.elapsed());
    result
}

enum HookOutcome {
    Pass,
    Suppress,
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
        // Windows must see the matching key-up even if Alt was released first,
        // Escape cancelled selection or Tab repeated while the key was held.
        let release_tab = !event.self_injected
            && key == key::TAB
            && transition == Transition::Up
            && std::mem::take(&mut state.native_tab_down);
        if let Some(delivery) = &mut state.alt_delivery {
            delivery.observe_key(event);
        } else if let Some(replay) = &mut state.alt_fallback {
            replay.observe_key(event);
        }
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

        route_key(state, event, release_tab)
    })
}

fn route_key(state: &mut HookState, event: KeyEvent, release_tab: bool) -> HookOutcome {
    let key = event.key;
    let readiness =
        InputReadiness::from_bits(state.shared.readiness.load(Ordering::Acquire));
    let pressed = state.sequence.pressed_keys();
    if matches!(key, key::LEFT_WINDOWS | key::RIGHT_WINDOWS)
        && event.transition == Transition::Down
        && !pressed.windows_down()
    {
        start_route::begin_windows_press();
    }
    let shift = state.standalone && pressed.windows_chord(event, true);
    let shortcut = state.standalone && (shift || pressed.windows_chord(event, false));
    let decision = state.sequence.transition(event, readiness.switcher);
    if state.standalone && !event.self_injected {
        let alt = pressed.windows_alt_chord(event);
        if key == key::ESCAPE && event.transition == Transition::Down {
            crate::applications::tiling::cancel_drag();
        }
        if matches!(decision, HookDecision::Pass)
            && ((shortcut && !shift) || alt)
            && crate::applications::tiling::post_key(state.ui_thread, key, alt)
        {
            start_route::claim_windows_chord();
            state.sequence.claim_key(key);
            return HookOutcome::Suppress;
        }
    }
    if release_tab {
        return HookOutcome::Pass;
    }
    if shortcut
        && matches!(decision, HookDecision::Pass)
        && crate::desktop::post_shortcut(state.ui_thread, key, shift)
    {
        start_route::claim_windows_chord();
        state.sequence.claim_key(key);
        return HookOutcome::Suppress;
    }
    match decision {
        HookDecision::Pass => HookOutcome::Pass,
        HookDecision::Suppress => HookOutcome::Suppress,
        HookDecision::Effect(effect) => {
            // Let Windows deliver only the initial chord to the shell. Further
            // Tab presses, Escape and Alt release stay in the same sequence.
            let native = match effect {
                SequenceEffect::Action(InputAction::AltTabBegin { sequence, .. }) => {
                    state.shared.handoff.request(sequence)
                }
                _ => false,
            };
            if !accept_effect(state, effect) {
                if native {
                    state.shared.handoff.clear();
                }
                return HookOutcome::Pass;
            }
            state.sequence.claim_key(key);
            if native {
                state.native_tab_down = true;
                HookOutcome::Pass
            } else {
                HookOutcome::Suppress
            }
        }
        HookDecision::EffectAndPass(effect) => {
            let _ = accept_effect(state, effect);
            HookOutcome::Pass
        }
    }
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
            let delta = if direction == CycleDirection::Forward {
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
