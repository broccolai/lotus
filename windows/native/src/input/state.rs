pub(super) use lotus_core::input::{
    HookDecision, InputSequence, KeyEvent, PressedKeys, SequenceEffect, Transition,
    is_physical_keyboard_key,
};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

pub(super) const fn transition_from_message(message: u32) -> Option<Transition> {
    match message {
        WM_KEYDOWN | WM_SYSKEYDOWN => Some(Transition::Down),
        WM_KEYUP | WM_SYSKEYUP => Some(Transition::Up),
        _ => None,
    }
}
