use std::ffi::c_void;
use std::mem::size_of;

use lotus_core::fullscreen::{ScreenRect, is_fullscreen_foreground};
use lotus_core::window::WindowId;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetClientRect, GetForegroundWindow, GetWindowLongW,
    GetWindowThreadProcessId, IsIconic, IsZoomed, WS_CAPTION,
};

use super::enumeration::should_include_window;
const FULLSCREEN_EDGE_TOLERANCE: i32 = 2;
pub(super) fn observe_fullscreen_window(own_process_id: u32) -> Option<WindowId> {
    let id = observe_foreground_window(own_process_id)?;
    is_fullscreen_window(id).then_some(id)
}
pub(super) fn is_fullscreen_window(id: WindowId) -> bool {
    let Some(hwnd) = hwnd_from_window_id(id) else {
        return false;
    };
    if unsafe { IsIconic(hwnd) }.as_bool() || !should_include_window(hwnd) {
        return false;
    }
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) }.cast_unsigned();
    if unsafe { IsZoomed(hwnd) }.as_bool() && style & WS_CAPTION.0 == WS_CAPTION.0 {
        return false;
    }
    let Some(window) = content_bounds(hwnd) else {
        return false;
    };
    let Some(monitor) = monitor_bounds(hwnd) else {
        return false;
    };
    is_fullscreen_foreground(
        true,
        screen_rect(window),
        screen_rect(monitor),
        FULLSCREEN_EDGE_TOLERANCE,
    )
}
pub(super) fn observe_foreground_window(own_process_id: u32) -> Option<WindowId> {
    let hwnd = unsafe { GetForegroundWindow() };
    let id = window_id(hwnd)?;
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut process_id)) };
    (process_id != 0 && process_id != own_process_id && should_include_window(hwnd))
        .then_some(id)
}
fn content_bounds(hwnd: HWND) -> Option<RECT> {
    let mut bounds = RECT::default();
    unsafe { GetClientRect(hwnd, &raw mut bounds) }.ok()?;
    let mut origin = POINT::default();
    unsafe { ClientToScreen(hwnd, &raw mut origin) }
        .as_bool()
        .then_some(())?;
    Some(RECT {
        left: origin.x.checked_add(bounds.left)?,
        top: origin.y.checked_add(bounds.top)?,
        right: origin.x.checked_add(bounds.right)?,
        bottom: origin.y.checked_add(bounds.bottom)?,
    })
}
fn monitor_bounds(hwnd: HWND) -> Option<RECT> {
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: u32_size::<MONITORINFO>(),
        ..MONITORINFO::default()
    };
    unsafe { GetMonitorInfoW(monitor, &raw mut info) }
        .as_bool()
        .then_some(info.rcMonitor)
}
const fn screen_rect(rect: RECT) -> ScreenRect {
    ScreenRect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}
fn window_id(hwnd: HWND) -> Option<WindowId> {
    (!hwnd.0.is_null())
        .then(|| u64::try_from(hwnd.0.addr()).ok())
        .flatten()
        .map(WindowId::new)
}
pub(super) fn hwnd_from_window_id(window: WindowId) -> Option<HWND> {
    let address = usize::try_from(window.get()).ok()?;
    (address != 0).then(|| HWND(std::ptr::with_exposed_provenance_mut::<c_void>(address)))
}
pub(super) fn same_monitor(left: HWND, right: HWND) -> bool {
    let (left, right) = unsafe {
        (
            MonitorFromWindow(left, MONITOR_DEFAULTTONEAREST),
            MonitorFromWindow(right, MONITOR_DEFAULTTONEAREST),
        )
    };
    !left.is_invalid() && left == right
}
#[allow(
    clippy::cast_possible_truncation,
    reason = "Win32 ABI scalar sizes are fixed and far below u32::MAX"
)]
const fn u32_size<T>() -> u32 {
    size_of::<T>() as u32
}

/// A separate desktop shares the Windows work area with other processes. Yield
/// the dock locally, without changing monitor work areas or moving app windows.
#[derive(Default)]
pub struct MaximizedDisplays {
    primary: bool,
    secondary: Vec<crate::platform::windows::display::ScreenArea>,
    observed: Option<std::time::Instant>,
}

impl MaximizedDisplays {
    pub fn refresh(&mut self, tracker: &super::WindowTracker, enabled: bool) {
        if !enabled {
            self.primary = false;
            self.secondary.clear();
            self.observed = None;
            return;
        }
        if self
            .observed
            .is_some_and(|time| time.elapsed() < std::time::Duration::from_millis(200))
        {
            return;
        }
        self.observed = Some(std::time::Instant::now());
        self.primary = false;
        self.secondary.clear();
        for window in tracker.current_windows() {
            let Some(hwnd) = hwnd_from_window_id(window.id) else {
                continue;
            };
            if !unsafe { IsZoomed(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
                continue;
            }
            let Some(display) = super::with_live_tracked_window(window.key(), |live| {
                should_include_window(live)
                    .then(|| crate::platform::windows::display::nearest_display(live).ok())
                    .flatten()
            })
            .flatten() else {
                continue;
            };
            if display.is_primary() {
                self.primary = true;
            } else if !self.secondary.contains(&display.bounds) {
                self.secondary.push(display.bounds);
            }
        }
    }

    pub const fn primary(&self) -> bool {
        self.primary
    }

    pub fn contains(&self, replica: &crate::window::DockReplicaWindow) -> bool {
        replica
            .display_bounds()
            .is_some_and(|bounds| self.secondary.contains(&bounds))
    }
}
