//! Give a new resizable app frame a useful work-area-relative starting size.
//! Never move a window after the user has taken control.
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            GWL_STYLE, GetWindowLongW, GetWindowRect, IsIconic, IsZoomed, SWP_ASYNCWINDOWPOS,
            SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, WS_THICKFRAME,
        },
    },
};

pub(super) fn initial_bounds(work: RECT, current: RECT, dpi: u32) -> Option<RECT> {
    let width = work.right - work.left;
    let height = work.bottom - work.top;
    let old_width = current.right - current.left;
    let old_height = current.bottom - current.top;
    if width <= 0 || height <= 0 || dpi == 0 || old_width <= 0 || old_height <= 0 {
        return None;
    }
    let scaled = |dip: i32| (i64::from(dip) * i64::from(dpi) + 48) / 96;
    // Only replace a compact provisional frame at the work area origin.
    if current.left != work.left
        || current.top != work.top
        || i64::from(old_width) > scaled(560)
        || i64::from(old_height) > scaled(400)
    {
        return None;
    }
    let axis = |extent: i32, old: i32, preferred: i32| {
        let limit = i64::from(extent) * 4 / 5;
        (limit.min(scaled(preferred)) as i32).max(old).min(extent)
    };
    let w = axis(width, old_width, 1024);
    let h = axis(height, old_height, 768);
    let x = work.left + (width - w) / 2;
    let y = work.top + (height - h) / 2;
    Some(RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    })
}

pub(super) fn place(hwnd: HWND) {
    let mut current = RECT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the presenter has just checked frame ownership. USER validates the
    // handle on each call. Local RECT and monitor buffers outlive these calls.
    unsafe {
        if IsIconic(hwnd).as_bool()
            || IsZoomed(hwnd).as_bool()
            || GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME.0 == 0
            || GetWindowRect(hwnd, &mut current).is_err()
            || !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
                .as_bool()
        {
            return;
        }
        let Some(r) = initial_bounds(info.rcWork, current, GetDpiForWindow(hwnd)) else {
            return;
        };
        let sent = SetWindowPos(
            hwnd,
            None,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_ASYNCWINDOWPOS,
        );
        println!(
            "phase=first-frame placement={r:?} before={current:?} queued={}",
            sent.is_ok()
        );
    }
}
