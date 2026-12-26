use std::mem::size_of;

use lotus_ui::geometry::DpiScale;
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::{BOOL, Error};

use crate::NativeError;

type Result<T> = std::result::Result<T, NativeError>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScreenArea {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl From<ScreenArea> for lotus_core::fullscreen::ScreenRect {
    fn from(area: ScreenArea) -> Self {
        Self {
            left: area.left,
            top: area.top,
            right: area.right,
            bottom: area.bottom,
        }
    }
}

impl From<lotus_core::fullscreen::ScreenRect> for ScreenArea {
    fn from(rect: lotus_core::fullscreen::ScreenRect) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

impl From<RECT> for ScreenArea {
    fn from(rectangle: RECT) -> Self {
        Self {
            left: rectangle.left,
            top: rectangle.top,
            right: rectangle.right,
            bottom: rectangle.bottom,
        }
    }
}

impl ScreenArea {
    pub const fn width(self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    pub const fn height(self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }

    pub const fn centered_origin(self, width: i32, height: i32) -> (i32, i32) {
        (
            self.left
                .saturating_add(self.width().saturating_sub(width) / 2),
            self.top
                .saturating_add(self.height().saturating_sub(height) / 2),
        )
    }

    pub fn clamp_origin_for_size(
        self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> (i32, i32) {
        let maximum_x = self.right.saturating_sub(width).max(self.left);
        let maximum_y = self.bottom.saturating_sub(height).max(self.top);
        (x.clamp(self.left, maximum_x), y.clamp(self.top, maximum_y))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Display {
    handle: HMONITOR,
    pub bounds: ScreenArea,
    pub work_area: ScreenArea,
    is_primary: bool,
}

impl Display {
    /// Windows includes Lotus's outer margin in rcWork so standard Maximize
    /// respects it. The dock itself and layouts that add the margin need the
    /// underlying work area, with the dock strip still reserved.
    pub(crate) fn without_margin(self, margin: i32) -> ScreenArea {
        let work = self.work_area;
        if margin > 0
            && work.left.checked_sub(self.bounds.left) == Some(margin)
            && work.top.checked_sub(self.bounds.top) == Some(margin)
            && self.bounds.right.checked_sub(work.right) == Some(margin)
            && self.bounds.bottom.saturating_sub(work.bottom) >= margin
        {
            ScreenArea {
                bottom: work.bottom + margin,
                ..self.bounds
            }
        } else {
            work
        }
    }

    pub(crate) fn has_work_area(self, area: ScreenArea) -> bool {
        display_info(self.handle)
            .is_ok_and(|current| current.bounds == self.bounds && current.work_area == area)
    }

    pub(crate) const fn monitor(self) -> HMONITOR {
        self.handle
    }

    pub(crate) const fn is_primary(self) -> bool {
        self.is_primary
    }

    pub fn dpi(self) -> Result<DpiScale> {
        let mut horizontal = 0;
        let mut vertical = 0;
        unsafe {
            GetDpiForMonitor(
                self.handle,
                MDT_EFFECTIVE_DPI,
                &raw mut horizontal,
                &raw mut vertical,
            )?;
        }
        Ok(DpiScale::from_system(horizontal))
    }
}

impl crate::WindowHandle {
    pub fn display_origin(self) -> Option<(i32, i32)> {
        nearest_display(self.raw())
            .ok()
            .map(|screen| (screen.bounds.left, screen.bounds.top))
    }
}

pub fn nearest_display(hwnd: HWND) -> Result<Display> {
    let handle = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    display_info(handle)
}

pub fn nearest_display_to_point(x: i32, y: i32) -> Result<Display> {
    let handle = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
    display_info(handle)
}

pub fn primary_display() -> Result<Display> {
    Ok(all_displays()?
        .into_iter()
        .find(|display| display.is_primary)
        .ok_or_else(no_display)?)
}

pub(crate) fn secondary_displays() -> Result<Vec<Display>> {
    Ok(all_displays()?
        .into_iter()
        .filter(|display| !display.is_primary)
        .collect())
}

pub(crate) fn all_displays() -> Result<Vec<Display>> {
    Ok(enumerate_displays()?.displays)
}

/// Placement recovery must distinguish an unreadable monitor from a disconnected one.
pub(crate) fn complete_display_snapshot() -> Option<Vec<Display>> {
    let snapshot = enumerate_displays().ok()?;
    (!snapshot.incomplete).then_some(snapshot.displays)
}

#[derive(Default)]
struct DisplayEnumeration {
    displays: Vec<Display>,
    incomplete: bool,
}

fn enumerate_displays() -> Result<DisplayEnumeration> {
    let mut displays = DisplayEnumeration::default();
    unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect_display),
            pointer_lparam(&raw mut displays),
        )
        .ok()?;
    }
    Ok(displays)
}

unsafe extern "system" fn collect_display(
    monitor: HMONITOR,
    _monitor_dc: HDC,
    _bounds: *mut RECT,
    state: LPARAM,
) -> BOOL {
    let snapshot = unsafe { &mut *(state.0 as *mut DisplayEnumeration) };
    match display_info(monitor) {
        Ok(display) => snapshot.displays.push(display),
        Err(_) => snapshot.incomplete = true,
    }
    BOOL(1)
}

fn display_info(handle: HMONITOR) -> Result<Display> {
    let mut info = MONITORINFO {
        cbSize: monitor_info_size(),
        ..MONITORINFO::default()
    };
    unsafe { GetMonitorInfoW(handle, &raw mut info).ok()? };
    Ok(Display {
        handle,
        bounds: info.rcMonitor.into(),
        work_area: info.rcWork.into(),
        is_primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

fn no_display() -> Error {
    Error::new(E_FAIL, "Lotus could not find a display monitor")
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "MONITORINFO is a fixed Win32 ABI structure far smaller than u32::MAX"
)]
const fn monitor_info_size() -> u32 {
    size_of::<MONITORINFO>() as u32
}

#[allow(
    clippy::cast_possible_wrap,
    reason = "Win32 LPARAM intentionally transports an in-process pointer-sized value"
)]
fn pointer_lparam<T>(pointer: *mut T) -> LPARAM {
    LPARAM(pointer.addr() as isize)
}
