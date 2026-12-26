use std::ffi::c_void;

use lotus_core::fullscreen::{FullscreenCoverage, ScreenRect};
use lotus_core::window::WindowId;
use windows::Win32::Foundation::{
    ERROR_SUCCESS, GetLastError, HWND, POINT, RECT, SetLastError,
};
use windows::Win32::Graphics::Gdi::MapWindowPoints;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetClientRect, GetForegroundWindow, GetWindowLongW,
    GetWindowThreadProcessId, IsIconic, IsZoomed, WS_CAPTION,
};

use super::enumeration::{foreground_candidate, should_include_window};
use crate::window::display::{nearest_display, nearest_display_to_point};

pub(super) fn observe_fullscreen_window(own_process_id: u32) -> Option<WindowId> {
    let id = observe_foreground_window(own_process_id)?;
    is_fullscreen_window(id).then_some(id)
}

pub(super) fn is_fullscreen_window(id: WindowId) -> bool {
    fullscreen_display(id).is_some()
}

/// A sliding dock can temporarily be over an adjacent display. Compare its
/// assigned monitor with the foreground window, never the moving dock HWND.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FullscreenDisplay(FullscreenCoverage);

impl FullscreenDisplay {
    pub fn primary(self) -> bool {
        nearest_display_to_point(0, 0)
            .is_ok_and(|display| self.0.covers(display.bounds.into()))
    }

    pub fn contains(self, replica: &crate::window::DockReplicaWindow) -> bool {
        replica
            .display_bounds()
            .is_some_and(|bounds| self.0.covers(bounds.into()))
    }
}

pub(super) fn fullscreen_display(id: WindowId) -> Option<FullscreenDisplay> {
    let hwnd = hwnd_from_window_id(id)?;
    if unsafe { IsIconic(hwnd) }.as_bool() || !foreground_candidate(hwnd) {
        return None;
    }
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) }.cast_unsigned();
    let captioned = style & WS_CAPTION.0 == WS_CAPTION.0;
    if captioned && unsafe { IsZoomed(hwnd) }.as_bool() {
        return None;
    }
    let client = content_bounds(hwnd)?;
    let display = nearest_display(hwnd).ok()?;
    FullscreenCoverage::classify(client, display.bounds.into(), captioned)
        .map(FullscreenDisplay)
}

pub(super) fn observe_foreground_window(own_process_id: u32) -> Option<WindowId> {
    let hwnd = unsafe { GetForegroundWindow() };
    let id = window_id(hwnd)?;
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut process_id)) };
    (process_id != 0 && process_id != own_process_id && foreground_candidate(hwnd))
        .then_some(id)
}

pub(in crate::applications) fn content_bounds(hwnd: HWND) -> Option<ScreenRect> {
    let mut bounds = RECT::default();
    unsafe { GetClientRect(hwnd, &raw mut bounds) }.ok()?;
    let mut corners = [
        POINT {
            x: bounds.left,
            y: bounds.top,
        },
        POINT {
            x: bounds.right,
            y: bounds.bottom,
        },
    ];
    // Mapping a pair also orders the edges of mirrored clients. Zero displacement
    // is normal for a fullscreen window at the primary origin.
    unsafe {
        SetLastError(ERROR_SUCCESS);
        if MapWindowPoints(Some(hwnd), None, &mut corners) == 0
            && GetLastError() != ERROR_SUCCESS
        {
            return None;
        }
    }
    Some(ScreenRect {
        left: corners[0].x,
        top: corners[0].y,
        right: corners[1].x,
        bottom: corners[1].y,
    })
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
/// A separate desktop shares the Windows work area with other processes. Yield
/// the dock locally, without changing monitor work areas or moving app windows.
#[derive(Default)]
pub struct MaximizedDisplays {
    primary: bool,
    secondary: Vec<crate::window::display::ScreenArea>,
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
                    .then(|| nearest_display(live).ok())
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
