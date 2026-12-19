//! Native acrylic shared by the dock and setup surfaces.
use std::ffi::c_void;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{BOOL, s, w};

const WINDOW_COMPOSITION_ATTRIBUTE_ACCENT_POLICY: i32 = 19;
const ACCENT_DISABLED: i32 = 0;
const ACCENT_ENABLE_ACRYLIC_BLUR_BEHIND: i32 = 4;

#[repr(C)]
struct AccentPolicy {
    state: i32,
    flags: i32,
    gradient_color: u32,
    animation_id: i32,
}

#[repr(C)]
struct CompositionAttributeData {
    attribute: i32,
    data: *mut c_void,
    size: usize,
}

type SetWindowCompositionAttribute =
    unsafe extern "system" fn(HWND, *mut CompositionAttributeData) -> BOOL;

/// Pass the foreground opportunity from the clicked consent window to Setup.
/// Windows still decides whether the calling process may transfer focus.
pub fn return_focus_to_setup(pid: u32) {
    if pid != 0 && pid != u32::MAX {
        // SAFETY: a scalar process ID is passed by value. Never grant ASFW_ANY.
        let _ = unsafe {
            windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid)
        };
    }
}

pub fn attach(window: &(impl HasWindowHandle + ?Sized), onboarding: bool) -> bool {
    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(native) = handle.as_raw() else {
        return false;
    };
    let hwnd = HWND(native.hwnd.get() as *mut _);
    let attribute = |key, value: i32| {
        // SAFETY: DWM copies the four-byte attribute while the window is borrowed.
        unsafe { DwmSetWindowAttribute(hwnd, key, (&raw const value).cast(), 4) }.is_ok()
    };
    attribute(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
    attribute(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0);
    if onboarding {
        attribute(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE.0);
        // Petal's near-clear native tint leaves the reading pane in charge of colour.
        let tint = u32::from_le_bytes([0x17, 0x17, 0x1b, 1]);
        // SAFETY: the window handle remains borrowed throughout this callback.
        return unsafe { apply_accent(hwnd, Some(tint)) };
    }
    attribute(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW.0)
}

/// Apply a desktop-sampling blur, or clear it when no tint is supplied.
///
/// # Safety
/// The caller must own a live window for the duration of the call.
pub unsafe fn apply_accent(hwnd: HWND, tint: Option<u32>) -> bool {
    let Ok(user32) = (unsafe { GetModuleHandleW(w!("user32.dll")) }) else {
        return false;
    };
    let Some(procedure) =
        (unsafe { GetProcAddress(user32, s!("SetWindowCompositionAttribute")) })
    else {
        return false;
    };
    // SAFETY: User32 owns this optional Win32 export. Its arguments are copied synchronously.
    let set_attribute: SetWindowCompositionAttribute =
        unsafe { std::mem::transmute(procedure) };

    let mut policy = AccentPolicy {
        state: if tint.is_some() {
            ACCENT_ENABLE_ACRYLIC_BLUR_BEHIND
        } else {
            ACCENT_DISABLED
        },
        flags: if tint.is_some() {
            2
        } else {
            0
        },
        gradient_color: tint.unwrap_or_default(),
        animation_id: 0,
    };
    let mut data = CompositionAttributeData {
        attribute: WINDOW_COMPOSITION_ATTRIBUTE_ACCENT_POLICY,
        data: (&raw mut policy).cast::<c_void>(),
        size: size_of::<AccentPolicy>(),
    };

    unsafe { set_attribute(hwnd, &raw mut data) }.as_bool()
}
