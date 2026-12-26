use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::WindowsAndMessaging::{
    WM_CANCELMODE, WM_CAPTURECHANGED, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_XBUTTONDOWN,
};

use super::{
    ContextMenuEvent, PointerEvent, is_context_menu_window, push_event, push_pointer_event,
    with_window_state,
};
use crate::window::interaction::{capture_pointer, release_pointer, track_pointer_leave};

pub(super) fn dispatch(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    use windows::Win32::System::SystemServices::MK_SHIFT;
    let shift = wparam.0 & MK_SHIFT.0 as usize != 0;
    let event = match message {
        WM_MOUSEMOVE => {
            if !should_forward_move(hwnd) {
                return Some(LRESULT(0));
            }
            let (x, y) = client_point_from_lparam(lparam);
            PointerEvent::Moved { x, y }
        }
        WM_MOUSELEAVE => {
            with_window_state(hwnd, |state| state.tracking_mouse_leave.set(false));
            PointerEvent::Left
        }
        WM_RBUTTONDOWN if is_context_menu_window(hwnd) => {
            let (x, y) = client_point_from_lparam(lparam);
            push_event(
                hwnd,
                ContextMenuEvent::PointerPressed {
                    x,
                    y,
                    secondary: true,
                },
            );
            // Let Windows generate WM_CONTEXTMENU on release.
            return None;
        }
        WM_LBUTTONDOWN => {
            with_window_state(hwnd, |state| state.left_press_shift.set(Some(shift)));
            capture_pointer(hwnd);
            let (x, y) = client_point_from_lparam(lparam);
            PointerEvent::LeftButtonPressed { x, y }
        }
        WM_LBUTTONUP => {
            let mut pressed = None;
            with_window_state(hwnd, |state| pressed = state.left_press_shift.take());
            release_pointer(hwnd);
            let Some(shift_at_press) = pressed else {
                return Some(LRESULT(0));
            };
            let (x, y) = client_point_from_lparam(lparam);
            // Keep the mouse message's modifiers across queued UI work.
            let released = PointerEvent::LeftButtonReleased {
                x,
                y,
                shift_held: shift_at_press || shift,
            };
            finish_press(hwnd, released);
            return Some(LRESULT(0));
        }
        WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_KILLFOCUS if is_context_menu_window(hwnd) => {
            push_pointer_event(hwnd, PointerEvent::Left);
            return None;
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            if message == WM_CANCELMODE && is_context_menu_window(hwnd) {
                push_pointer_event(hwnd, PointerEvent::Left);
            }
            cancel_pointer_if_pressed(hwnd);
            return Some(LRESULT(0));
        }
        _ => return None,
    };
    push_pointer_event(hwnd, event);
    Some(LRESULT(0))
}

fn should_forward_move(hwnd: HWND) -> bool {
    let mut forward = false;
    with_window_state(hwnd, |state| {
        let tracked = state.tracking_mouse_leave.get() || track_pointer_leave(hwnd);
        state.tracking_mouse_leave.set(tracked);
        // Untracked hover can stick, but a drag still needs every move.
        forward = tracked || state.left_press_shift.get().is_some();
    });
    forward
}

fn finish_press(hwnd: HWND, event: PointerEvent) {
    with_window_state(hwnd, |state| {
        state.push_pointer(hwnd, event);
        // Leave can clear a pending click, so deliver it only after the press ends.
        if !state.tracking_mouse_leave.get() {
            state.push_pointer(hwnd, PointerEvent::Left);
        }
    });
}

fn cancel_pointer_if_pressed(hwnd: HWND) {
    let mut was_pressed = false;
    with_window_state(hwnd, |state| {
        was_pressed = state.left_press_shift.take().is_some();
    });
    if was_pressed {
        finish_press(hwnd, PointerEvent::Cancelled);
    }
    release_pointer(hwnd);
}

pub(super) fn client_point_from_lparam(lparam: LPARAM) -> (i32, i32) {
    let packed = lparam.0.cast_unsigned();
    let x = i16::from_ne_bytes(
        u16::try_from(packed & 0xFFFF)
            .unwrap_or_default()
            .to_ne_bytes(),
    );
    let y = i16::from_ne_bytes(
        u16::try_from((packed >> 16) & 0xFFFF)
            .unwrap_or_default()
            .to_ne_bytes(),
    );
    (i32::from(x), i32::from(y))
}
