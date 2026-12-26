//! Same-session placement for ordinary, restored top-level windows.
use std::sync::Arc;

use lotus_core::fullscreen::FullscreenCoverage;
use lotus_core::window::TrackedWindowKey;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICEW, EnumDisplayDevicesW, GetMonitorInfoW,
    MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EDD_GET_DEVICE_INTERFACE_NAME, GA_ROOT, GUI_CARETBLINKING, GUITHREADINFO, GW_OWNER,
    GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetGUIThreadInfo, GetWindow, GetWindowLongW,
    GetWindowRect, IsHungAppWindow, IsIconic, IsWindowVisible, IsZoomed,
    SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowPos, WS_CAPTION, WS_CHILD, WS_DISABLED, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME,
};
use windows::core::PCWSTR;

use super::window_tracker::{
    taskbar_suppressed, tracked_window_thread, with_live_tracked_window,
};
use crate::window::display::{Display, ScreenArea, complete_display_snapshot};

#[derive(Clone, Eq, PartialEq)]
struct Workspace {
    device: Arc<[u16]>,
    bounds: ScreenArea,
    work: ScreenArea,
    dpi: u32,
}

pub struct Workspaces(Vec<Workspace>);

#[derive(Clone, Eq, PartialEq)]
pub struct Placement {
    key: TrackedWindowKey,
    workspace: Workspace,
    rect: ScreenArea,
}

impl Workspaces {
    /// Cache only across tracker updates within a single topology generation.
    pub fn read() -> Option<Self> {
        let mut screens: Vec<Workspace> = Vec::new();
        for display in complete_display_snapshot()? {
            let device = device_path(display)?;
            if screens.iter().any(|screen| screen.device == device)
                || !contains(display.bounds, display.work_area)
            {
                return None;
            }
            screens.push(Workspace {
                device,
                bounds: display.bounds,
                work: display.work_area,
                dpi: display.dpi().ok()?.dpi(),
            });
        }
        (!screens.is_empty()).then_some(Self(screens))
    }

    pub fn includes(&self, placement: &Placement) -> bool {
        self.0
            .iter()
            .any(|screen| screen.device == placement.workspace.device)
    }

    pub fn capture(&self, key: TrackedWindowKey) -> Option<Placement> {
        with_live_tracked_window(key, |hwnd| self.observe(hwnd, key))?
    }

    fn observe(&self, hwnd: HWND, key: TrackedWindowKey) -> Option<Placement> {
        if key.incarnation == 0 {
            return None;
        }
        let rect = ordinary_window(hwnd, tracked_window_thread(key)?)?;
        let workspace = self.0.iter().find(|screen| contains(screen.work, rect))?;
        if FullscreenCoverage::classify(rect.into(), workspace.bounds.into(), false)
            .is_some()
        {
            return None;
        }
        Some(Placement {
            key,
            workspace: workspace.clone(),
            rect,
        })
    }

    fn destination(
        &self,
        original: &Placement,
        displaced: &Placement,
    ) -> Option<(i32, i32)> {
        let target = self
            .0
            .iter()
            .find(|screen| screen.device == original.workspace.device)?;
        if original.key != displaced.key
            || target.device == displaced.workspace.device
            || target.dpi != original.workspace.dpi
            || target.dpi != displaced.workspace.dpi
            || original.rect.width() != displaced.rect.width()
            || original.rect.height() != displaced.rect.height()
        {
            return None;
        }
        let (x, y) = original.offset()?;
        let left = target.work.left.checked_add(x)?;
        let top = target.work.top.checked_add(y)?;
        let rect = ScreenArea {
            left,
            top,
            right: left.checked_add(displaced.rect.width())?,
            bottom: top.checked_add(displaced.rect.height())?,
        };
        (contains(target.work, rect)
            && FullscreenCoverage::classify(rect.into(), target.bounds.into(), false)
                .is_none())
        .then_some((left, top))
    }
}

impl Placement {
    fn offset(&self) -> Option<(i32, i32)> {
        Some((
            self.rect.left.checked_sub(self.workspace.work.left)?,
            self.rect.top.checked_sub(self.workspace.work.top)?,
        ))
    }

    /// A primary display change can translate the entire desktop.
    pub fn unchanged_on_display(&self, other: &Self) -> bool {
        self.key == other.key
            && self.workspace.device == other.workspace.device
            && self.workspace.dpi == other.workspace.dpi
            && self.rect.width() == other.rect.width()
            && self.rect.height() == other.rect.height()
            && self
                .offset()
                .is_some_and(|offset| Some(offset) == other.offset())
    }

    pub fn can_restore(
        &self,
        key: TrackedWindowKey,
        displaced: &Self,
        screens: &Workspaces,
    ) -> bool {
        screens.destination(self, displaced).is_some()
            && screens.capture(key).as_ref() == Some(displaced)
    }

    /// Only an explicit action may call this. Success means User32 accepted
    /// the request. Never retry or force an application to accept the move.
    pub fn request_restore(
        &self,
        key: TrackedWindowKey,
        displaced: &Self,
        expected: &Workspaces,
    ) -> bool {
        let Some(screens) = Workspaces::read() else {
            return false;
        };
        if !expected.0.iter().any(|target| {
            target.device == self.workspace.device && screens.0.contains(target)
        }) {
            return false;
        }
        let Some((x, y)) = screens.destination(self, displaced) else {
            return false;
        };
        with_live_tracked_window(key, |hwnd| {
            if screens.observe(hwnd, key).as_ref() != Some(displaced) {
                return false;
            }
            unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    x,
                    y,
                    0,
                    0,
                    SWP_ASYNCWINDOWPOS
                        | SWP_NOSIZE
                        | SWP_NOACTIVATE
                        | SWP_NOZORDER
                        | SWP_NOOWNERZORDER,
                )
            }
            .is_ok()
        }) == Some(true)
    }
}

fn contains(area: ScreenArea, rect: ScreenArea) -> bool {
    rect.left < rect.right
        && rect.top < rect.bottom
        && rect.left >= area.left
        && rect.top >= area.top
        && rect.right <= area.right
        && rect.bottom <= area.bottom
}

fn ordinary_window(hwnd: HWND, thread: u32) -> Option<ScreenArea> {
    let rect = eligible_frame(hwnd)?;
    let mut gui = GUITHREADINFO {
        cbSize: u32::try_from(size_of::<GUITHREADINFO>()).ok()?,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(thread, &raw mut gui) }.ok()?;
    (gui.flags.0 & !GUI_CARETBLINKING.0 == 0 && gui.hwndCapture.is_invalid())
        .then_some(rect)
}

pub(super) fn eligible_frame(hwnd: HWND) -> Option<ScreenArea> {
    if unsafe { IsZoomed(hwnd) }.as_bool() {
        return None;
    }
    resizable_frame(hwnd)
}

pub(super) fn has_resizable_style(hwnd: HWND) -> bool {
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) }.cast_unsigned();
    let extended = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) }.cast_unsigned();
    resizable_style(style, extended)
}

fn resizable_style(style: u32, extended: u32) -> bool {
    let required = (WS_CAPTION | WS_THICKFRAME).0;
    style & required == required
        && style & (WS_CHILD | WS_DISABLED | WS_POPUP).0 == 0
        && extended
            & (WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE
                | WS_EX_TOPMOST
                | WS_EX_TRANSPARENT
                | WS_EX_LAYERED)
                .0
            == 0
}

pub(super) fn resizable_frame(hwnd: HWND) -> Option<ScreenArea> {
    let mut cloaked = 0_u32;
    let mut rect = RECT::default();
    // SAFETY: all output buffers are local, with sizes matching the API types.
    unsafe {
        if !has_resizable_style(hwnd)
            || GetAncestor(hwnd, GA_ROOT) != hwnd
            || GetWindow(hwnd, GW_OWNER).is_ok()
            || !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
            || IsHungAppWindow(hwnd).as_bool()
            || taskbar_suppressed(hwnd)
        {
            return None;
        }
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4).ok()?;
        GetWindowRect(hwnd, &raw mut rect).ok()?;
    }
    (cloaked == 0).then(|| rect.into())
}

// Unlike a work-area lease, placement cannot fall back to bounds or choose
// the first output in a clone group. Require one active device interface.
fn device_path(display: Display) -> Option<Arc<[u16]>> {
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: u32::try_from(size_of::<MONITORINFOEXW>()).ok()?,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(display.monitor(), &raw mut info.monitorInfo) }
        .ok()
        .ok()?;
    if ScreenArea::from(info.monitorInfo.rcMonitor) != display.bounds
        || ScreenArea::from(info.monitorInfo.rcWork) != display.work_area
    {
        return None;
    }
    let mut path = None;
    for index in 0.. {
        let mut device = DISPLAY_DEVICEW {
            cb: u32::try_from(size_of::<DISPLAY_DEVICEW>()).ok()?,
            ..Default::default()
        };
        if !unsafe {
            EnumDisplayDevicesW(
                PCWSTR(info.szDevice.as_ptr()),
                index,
                &raw mut device,
                EDD_GET_DEVICE_INTERFACE_NAME,
            )
        }
        .as_bool()
        {
            break;
        }
        if device.StateFlags.contains(DISPLAY_DEVICE_ACTIVE) {
            let end = device.DeviceID.iter().position(|&unit| unit == 0)?;
            if path.is_some() || end == 0 {
                return None;
            }
            path = Some(Arc::from(&device.DeviceID[..end]));
        }
    }
    path
}

#[test]
fn resizable_frames_exclude_borderless_windows_and_overlays() {
    let framed = WS_CAPTION | WS_THICKFRAME;
    assert!(resizable_style(framed.0, 0));
    for style in [WS_POPUP, WS_THICKFRAME, WS_CAPTION, WS_POPUP | framed] {
        assert!(!resizable_style(style.0, 0));
    }
    for overlay in [
        WS_EX_TOPMOST,
        WS_EX_TOOLWINDOW,
        WS_EX_NOACTIVATE,
        WS_EX_LAYERED,
    ] {
        assert!(!resizable_style(framed.0, overlay.0));
    }
}
