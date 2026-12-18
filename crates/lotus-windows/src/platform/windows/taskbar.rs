use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW};
use windows::core::{PCWSTR, w};

pub(crate) fn taskbar_windows() -> Vec<HWND> {
    let mut windows = Vec::new();
    // SAFETY: Static class strings are NUL-terminated and a null title accepts any title.
    if let Ok(primary) = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) } {
        windows.push(primary);
    }

    let mut previous = None;
    loop {
        // SAFETY: The search is restricted to top-level windows of the exact secondary
        // taskbar class; `previous` is either null or a handle returned by this loop.
        let Ok(hwnd) = (unsafe {
            FindWindowExW(None, previous, w!("Shell_SecondaryTrayWnd"), PCWSTR::null())
        }) else {
            break;
        };
        windows.push(hwnd);
        previous = Some(hwnd);
    }

    windows
}
