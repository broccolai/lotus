use lotus_core::window::TrackedWindowKey;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, IsIconic, IsWindowVisible, SW_RESTORE, SW_SHOWNOACTIVATE,
    ShowWindowAsync, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
};

use super::activation::ActivationError;
use super::window_tracker::with_live_tracked_window;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RestoreState {
    Normal,
    Maximized,
}

pub fn state(key: TrackedWindowKey) -> Option<RestoreState> {
    with_live_tracked_window(key, minimized_state).flatten()
}

fn minimized_state(hwnd: HWND) -> Option<RestoreState> {
    if !unsafe { IsIconic(hwnd).as_bool() && IsWindowVisible(hwnd).as_bool() } {
        return None;
    }
    let mut cloaked = 0_u32;
    unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4) }
        .ok()?;
    if cloaked != 0 || super::window_tracker::taskbar_suppressed(hwnd) {
        return None;
    }

    let mut placement = WINDOWPLACEMENT {
        length: u32::try_from(size_of::<WINDOWPLACEMENT>()).ok()?,
        ..WINDOWPLACEMENT::default()
    };
    // On an unreadable placement, preserve the system restore path rather than
    // risk forcing a previously maximized window to its normal rectangle.
    if unsafe { GetWindowPlacement(hwnd, &raw mut placement) }.is_err()
        || placement.flags.contains(WPF_RESTORETOMAXIMIZED)
    {
        Some(RestoreState::Maximized)
    } else {
        Some(RestoreState::Normal)
    }
}

pub fn restore_secondary(key: TrackedWindowKey) -> Result<(), ActivationError> {
    let command = match state(key) {
        Some(RestoreState::Normal) => SW_SHOWNOACTIVATE,
        Some(RestoreState::Maximized) => SW_RESTORE,
        None => return Ok(()),
    };
    let accepted = with_live_tracked_window(key, |hwnd| {
        unsafe { ShowWindowAsync(hwnd, command) }.as_bool()
    });
    if accepted == Some(false) {
        return Err(ActivationError::PresentationDenied {
            window: key,
            operation: "group restore",
        });
    }
    Ok(())
}
