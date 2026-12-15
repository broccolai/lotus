//! Windows 11 material for the standalone Settings companion.
//! Keep its window handle local to the UI callback and independent of the shell runtime.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Graphics::Dwm::{
    DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};

/// Request system acrylic. The caller paints an opaque canvas if DWM declines.
pub fn attach(window: &(impl HasWindowHandle + ?Sized)) -> bool {
    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(native) = handle.as_raw() else {
        return false;
    };
    let attribute = |key: i32, value: i32| {
        // SAFETY: the borrowed window stays alive for this synchronous call.
        // All three DWM attributes accept a four-byte integer copied by DWM.
        unsafe {
            DwmSetWindowAttribute(
                native.hwnd.get() as *mut _,
                key.cast_unsigned(),
                (&raw const value).cast(),
                4,
            ) >= 0
        }
    };
    attribute(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
    attribute(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
    attribute(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW)
}
