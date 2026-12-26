use std::time::Duration;

use lotus_core::window::TrackedWindowKey;
use lotus_ui::geometry::{DpiScale, PhysicalRect, PhysicalUnsignedPoint};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE,
    DWMWA_TRANSITIONS_FORCEDISABLED, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail,
    DwmSetWindowAttribute, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, GetFocus, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
    VK_XBUTTON1, VK_XBUTTON2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetCursorPos, GetForegroundWindow, GetWindowRect,
    HWND_TOPMOST, LWA_ALPHA, SPI_GETMOUSEHOVERTIME, SWP_NOACTIVATE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetLayeredWindowAttributes,
    SetWindowPos, SystemParametersInfoW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT, WS_POPUP, WindowFromPoint,
};
use windows::core::w;

use super::display::{Display, ScreenArea, nearest_display};
use super::interaction::track_pointer_leave;
use crate::WindowHandle;
use crate::applications::window_tracker::{
    is_live_tracked_window, with_live_tracked_window,
};

pub fn hover_delay() -> Duration {
    let mut millis = 0_u32;
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETMOUSEHOVERTIME,
            0,
            Some((&raw mut millis).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )
    };
    Duration::from_millis(u64::from(millis.max(400)))
}

#[derive(Eq, PartialEq)]
pub struct PeekTarget {
    picker: WindowHandle,
    source: TrackedWindowKey,
    image: PhysicalRect,
    popup: ScreenArea,
    display: Display,
    dpi: DpiScale,
}

impl PeekTarget {
    pub fn capture(
        picker: WindowHandle,
        source: TrackedWindowKey,
        image: PhysicalRect,
    ) -> Option<Self> {
        let hwnd = picker.raw();
        let mut cursor = POINT::default();
        let mut popup = RECT::default();
        unsafe {
            if GetForegroundWindow() != hwnd
                || GetFocus() != hwnd
                || !GetCapture().is_invalid()
                || [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2]
                    .iter()
                    .any(|key| GetAsyncKeyState(i32::from(key.0)) < 0)
            {
                return None;
            }
            GetCursorPos(&raw mut cursor).ok()?;
            if WindowFromPoint(cursor) != hwnd
                || !ScreenToClient(hwnd, &raw mut cursor).as_bool()
            {
                return None;
            }
            GetWindowRect(hwnd, &raw mut popup).ok()?;
        }
        let point = PhysicalUnsignedPoint::new(
            cursor.x.try_into().ok()?,
            cursor.y.try_into().ok()?,
        );
        if !image.contains(point) || !is_live_tracked_window(source) {
            return None;
        }
        Some(Self {
            picker,
            source,
            image,
            popup: popup.into(),
            display: nearest_display(hwnd).ok()?,
            dpi: DpiScale::new(unsafe { GetDpiForWindow(hwnd) })?,
        })
    }

    pub fn image(&self) -> (TrackedWindowKey, PhysicalRect) {
        (self.source, self.image)
    }

    pub fn current(&self) -> bool {
        Self::capture(self.picker, self.source, self.image).as_ref() == Some(self)
    }

    pub fn show(&self) -> Option<PeekWindow> {
        if !self.current() {
            return None;
        }
        let mut overlay = PeekWindow::create(self.popup)?;
        // Return the owned registration through the identity guard so even a
        // source destroyed during registration releases the relationship.
        let thumbnail = with_live_tracked_window(self.source, |source| unsafe {
            DwmRegisterThumbnail(overlay.hwnd, source)
                .ok()
                .map(Thumbnail)
        })??;
        let handle = thumbnail.0;
        overlay.thumbnail = Some(thumbnail);
        let size = unsafe { DwmQueryThumbnailSourceSize(handle) }.ok()?;
        let rect = placement(self.display.work_area, self.popup, self.dpi, size)?;
        if rect.width() <= i32::try_from(self.image.width()).ok()?
            && rect.height() <= i32::try_from(self.image.height()).ok()?
        {
            return None;
        }
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE,
            rcDestination: RECT {
                right: rect.width(),
                bottom: rect.height(),
                ..RECT::default()
            },
            fVisible: true.into(),
            ..DWM_THUMBNAIL_PROPERTIES::default()
        };
        unsafe {
            // Give DWM a full-size destination before publishing the image.
            SetWindowPos(
                overlay.hwnd,
                None,
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
            .ok()?;
            DwmUpdateThumbnailProperties(handle, &raw const properties).ok()?;
            // The ordinary move path tolerates a failed leave subscription.
            // A persistent overlay must have a way to dismiss on exit.
            if !self.current() || !track_pointer_leave(self.picker.raw()) {
                return None;
            }
            SetWindowPos(
                overlay.hwnd,
                Some(HWND_TOPMOST),
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .ok()?;
        }
        Some(overlay)
    }
}

// Keep the picker and its pointer corridor unobstructed. Prefer the larger
// vertical gap and never stretch a small source beyond its native dimensions.
fn placement(
    area: ScreenArea,
    popup: ScreenArea,
    dpi: DpiScale,
    size: SIZE,
) -> Option<ScreenArea> {
    let gap = dpi.physical_i32(12);
    let above = popup.top.saturating_sub(area.top);
    let below = area.bottom.saturating_sub(popup.bottom);
    let max_width = (area.width().saturating_sub(2 * gap)).min(dpi.physical_i32(800));
    let max_height = (above.max(below).saturating_sub(2 * gap)).min(dpi.physical_i32(500));
    if size.cx <= 0 || size.cy <= 0 || max_width <= 0 || max_height <= 0 {
        return None;
    }
    let scale = |length, limit, base| {
        i32::try_from(i64::from(length) * i64::from(limit) / i64::from(base))
            .unwrap_or(i32::MAX)
    };
    let width = size
        .cx
        .min(max_width)
        .min(scale(size.cx, max_height, size.cy));
    let height = size
        .cy
        .min(max_height)
        .min(scale(size.cy, max_width, size.cx));
    if width.min(height) < dpi.physical_i32(48) {
        return None;
    }
    let (x, _) = popup.centered_origin(width, height);
    let left = x.clamp(area.left + gap, area.right - gap - width);
    let top = if above >= below {
        popup.top - gap - height
    } else {
        popup.bottom + gap
    };
    Some(ScreenArea {
        left,
        top,
        right: left + width,
        bottom: top + height,
    })
}

pub struct PeekWindow {
    hwnd: HWND,
    thumbnail: Option<Thumbnail>,
}

impl PeekWindow {
    fn create(popup: ScreenArea) -> Option<Self> {
        // A layered transparent window passes mouse input through even to
        // other processes. Keep it hidden until DWM accepts the thumbnail.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                None,
                WS_POPUP,
                popup.left,
                popup.top,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .ok()?;
        let overlay = Self {
            hwnd,
            thumbnail: None,
        };
        let disabled = 1_i32;
        unsafe {
            SetLayeredWindowAttributes(hwnd, COLORREF(0), u8::MAX, LWA_ALPHA).ok()?;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&raw const disabled).cast(),
                u32::try_from(size_of::<i32>()).ok()?,
            )
            .ok()?;
        }
        Some(overlay)
    }
}

impl Drop for PeekWindow {
    fn drop(&mut self) {
        self.thumbnail = None;
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

struct Thumbnail(isize);

impl Drop for Thumbnail {
    fn drop(&mut self) {
        let _ = unsafe { DwmUnregisterThumbnail(self.0) };
    }
}
