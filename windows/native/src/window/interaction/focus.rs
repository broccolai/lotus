use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, GetFocus, SetActiveWindow, SetFocus,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, IDC_ARROW, IDC_HAND, IDC_SIZEWE, LoadCursorW,
    SetCursor, SetForegroundWindow,
};

use crate::NativeError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FocusClaim {
    Owned,
    Requested,
    Denied,
}

impl FocusClaim {
    pub(crate) const fn is_owned(self) -> bool {
        matches!(self, Self::Owned)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PointerCursor {
    #[default]
    Arrow,
    Hand,
    HorizontalResize,
}

impl PointerCursor {
    pub(crate) fn apply(self) -> Result<(), NativeError> {
        let resource = match self {
            Self::Arrow => IDC_ARROW,
            Self::Hand => IDC_HAND,
            Self::HorizontalResize => IDC_SIZEWE,
        };
        let cursor = unsafe { LoadCursorW(None, resource)? };
        unsafe { SetCursor(Some(cursor)) };
        Ok(())
    }
}

/// Claim a Lotus window on this UI thread without joining a foreign input queue.
pub(crate) fn claim_keyboard_focus(hwnd: HWND) -> FocusClaim {
    if owns_keyboard_focus(hwnd) || focus_once(hwnd) {
        return FocusClaim::Owned;
    }

    FocusClaim::Denied
}

/// Claims a particular top-level window for delayed exact-window actions.
///
/// This deliberately does not treat a sibling owned by the same process as success:
/// picker and Alt+Tab must claim their presented HWND.
pub(crate) fn activate_exact_window(hwnd: HWND) -> FocusClaim {
    if owns_exact_foreground(hwnd) {
        return FocusClaim::Owned;
    }

    // With separate input queues, Windows dispatches foreign activation
    // asynchronously. Attaching queues would make a hung target block Lotus.
    let requested = unsafe { SetForegroundWindow(hwnd) }.as_bool();
    let claim = exact_foreground_claim(hwnd, unsafe { GetForegroundWindow() });
    if claim.is_owned() {
        claim
    } else if requested {
        FocusClaim::Requested
    } else {
        FocusClaim::Denied
    }
}

fn focus_once(hwnd: HWND) -> bool {
    unsafe {
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetActiveWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    owns_keyboard_focus(hwnd)
}

fn owns_exact_foreground(hwnd: HWND) -> bool {
    unsafe { GetForegroundWindow() == hwnd }
}

fn exact_foreground_claim(requested: HWND, foreground: HWND) -> FocusClaim {
    if requested == foreground {
        FocusClaim::Owned
    } else {
        FocusClaim::Denied
    }
}

fn owns_keyboard_focus(hwnd: HWND) -> bool {
    unsafe {
        GetForegroundWindow() == hwnd && GetActiveWindow() == hwnd && GetFocus() == hwnd
    }
}
