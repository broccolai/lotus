use lotus_core::fullscreen::FullscreenCoverage;
use lotus_core::window::TrackedWindowKey;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::SystemServices::SS_GRAYRECT;
use windows::Win32::UI::Input::KeyboardAndMouse::GetCapture;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetWindowRect, HWND_TOPMOST, IsIconic, IsWindowVisible,
    IsZoomed, LWA_ALPHA, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
    SWP_NOZORDER, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowPos, WINDOW_STYLE,
    WS_DLGFRAME, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    WS_POPUP,
};
use windows::core::w;

use super::window_tracker::with_live_tracked_window;
use crate::WindowHandle;
use crate::window::SignedPoint;
use crate::window::display::{
    Display, ScreenArea, nearest_display, nearest_display_to_point,
};
use crate::window::interaction::{drag_threshold, release_pointer};

/// One captured thumbnail gesture. Only commit can reposition the foreign window.
pub struct ThumbnailDrag {
    owner: WindowHandle,
    popup: Option<ScreenArea>,
    key: TrackedWindowKey,
    origin: SignedPoint,
    threshold: (u32, u32),
    source: Option<Source>,
    dragging: bool,
    preview: Option<Preview>,
}

impl ThumbnailDrag {
    pub fn begin(owner: WindowHandle, key: TrackedWindowKey, origin: SignedPoint) -> Self {
        Self {
            owner,
            popup: bounds(owner.raw()),
            key,
            origin,
            threshold: drag_threshold(owner.raw()),
            source: Source::read(key),
            dragging: false,
            preview: None,
        }
    }

    pub fn popup_unchanged(&self) -> bool {
        self.popup.is_some() && self.popup == bounds(self.owner.raw())
    }

    pub fn cancel(self) {
        release_pointer(self.owner.raw());
    }

    pub fn is_drag(&self, client: SignedPoint) -> bool {
        self.dragging
            || self.origin.x.abs_diff(client.x) >= self.threshold.0
            || self.origin.y.abs_diff(client.y) >= self.threshold.1
    }

    pub fn update(&mut self, client: SignedPoint) {
        if !self.is_drag(client) {
            return;
        }
        self.dragging = true;
        let mut point = POINT {
            x: client.x,
            y: client.y,
        };
        // The queue can already contain button-up. Keep the last visible
        // preview for that release. Capture loss instead queues a dismissal.
        if unsafe { GetCapture() } != self.owner.raw() {
            return;
        }
        if !unsafe { ClientToScreen(self.owner.raw(), &raw mut point) }.as_bool() {
            self.preview = None;
            return;
        }
        let screen = SignedPoint {
            x: point.x,
            y: point.y,
        };
        let Some(target) = self.target(screen) else {
            self.preview = None;
            return;
        };
        if self
            .preview
            .as_ref()
            .is_some_and(|shown| shown.target == target)
        {
            return;
        }
        if let Some(mut preview) = self.preview.take().or_else(|| Preview::create(target))
            && preview.show(target)
        {
            self.preview = Some(preview);
        }
    }

    fn target(&self, screen: SignedPoint) -> Option<Target> {
        let source = self.source?;
        if contains(self.popup?, screen) || !self.popup_unchanged() {
            return None;
        }
        let display = nearest_display_to_point(screen.x, screen.y).ok()?;
        if display.monitor() == source.display.monitor()
            || !contains(display.bounds, screen)
        {
            return None;
        }
        let dpi = display.dpi().ok()?.dpi();
        let area = placement(
            source.rect,
            source.dpi,
            display.work_area,
            dpi,
            screen,
            source.maximized,
        )?;
        Some(Target { display, dpi, area })
    }

    pub fn commit(self, screen: SignedPoint) -> bool {
        let Some(preview) = &self.preview else {
            return false;
        };
        // A release can be a few pixels ahead of the last mouse move. Use the
        // exact last shown rectangle, but never transfer it to another display.
        let shown = preview.target;
        if self.target(screen).is_none_or(|now| {
            now.display != shown.display
                || now.dpi != shown.dpi
                || now.area.left.abs_diff(shown.area.left) > self.threshold.0
                || now.area.top.abs_diff(shown.area.top) > self.threshold.1
        }) || Source::read(self.key) != self.source
        {
            return false;
        }
        let area = shown.area;
        with_live_tracked_window(self.key, |hwnd| unsafe {
            SetWindowPos(
                hwnd,
                None,
                area.left,
                area.top,
                area.width(),
                area.height(),
                SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
            )
            .is_ok()
        })
        .unwrap_or(false)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Source {
    display: Display,
    dpi: u32,
    rect: ScreenArea,
    maximized: bool,
}

impl Source {
    fn read(key: TrackedWindowKey) -> Option<Self> {
        with_live_tracked_window(key, |hwnd| {
            // Iconic bounds are not restore bounds. Never restore a window to
            // measure it or to transfer it between monitors.
            if unsafe { IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() } {
                return None;
            }
            let display = nearest_display(hwnd).ok()?;
            let rect = bounds(hwnd)?;
            let maximized = unsafe { IsZoomed(hwnd) }.as_bool();
            if !maximized
                && FullscreenCoverage::classify(rect.into(), display.bounds.into(), false)
                    .is_some()
            {
                return None;
            }
            Some(Self {
                display,
                dpi: display.dpi().ok()?.dpi(),
                rect,
                maximized,
            })
        })?
    }
}

fn bounds(hwnd: HWND) -> Option<ScreenArea> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &raw mut rect) }.ok()?;
    Some(rect.into())
}

fn contains(area: ScreenArea, point: SignedPoint) -> bool {
    (area.left..area.right).contains(&point.x) && (area.top..area.bottom).contains(&point.y)
}

fn placement(
    source: ScreenArea,
    source_dpi: u32,
    work: ScreenArea,
    dpi: u32,
    cursor: SignedPoint,
    maximized: bool,
) -> Option<ScreenArea> {
    if work.width() <= 0 || work.height() <= 0 || source_dpi == 0 || dpi == 0 {
        return None;
    }
    if maximized {
        return Some(work);
    }
    let scale = |size: i32, limit: i32| {
        let divisor = i64::from(source_dpi);
        let scaled = (i64::from(size) * i64::from(dpi) + divisor / 2) / divisor;
        i32::try_from(scaled.clamp(1, i64::from(limit))).ok()
    };
    if source.width() <= 0 || source.height() <= 0 {
        return None;
    }
    let width = scale(source.width(), work.width())?;
    let height = scale(source.height(), work.height())?;
    let (left, top) = work.clamp_origin_for_size(
        cursor.x.saturating_sub(width / 2),
        cursor.y.saturating_sub(height / 2),
        width,
        height,
    );
    Some(ScreenArea {
        left,
        top,
        right: left + width,
        bottom: top + height,
    })
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Target {
    display: Display,
    dpi: u32,
    area: ScreenArea,
}

struct Preview {
    hwnd: HWND,
    target: Target,
}

impl Preview {
    fn create(target: Target) -> Option<Self> {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
                w!("STATIC"),
                None,
                WS_POPUP | WS_DLGFRAME | WINDOW_STYLE(SS_GRAYRECT.0),
                target.area.left,
                target.area.top,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .ok()?;
        let preview = Self { hwnd, target };
        unsafe { SetLayeredWindowAttributes(hwnd, COLORREF::default(), 80, LWA_ALPHA) }
            .ok()?;
        Some(preview)
    }

    fn show(&mut self, target: Target) -> bool {
        let area = target.area;
        self.target = target;
        unsafe {
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                area.left,
                area.top,
                area.width(),
                area.height(),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }
        .is_ok()
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

#[cfg(test)]
mod tests {
    use super::{ScreenArea, SignedPoint, placement};

    #[test]
    fn transfer_scales_and_clamps_in_destination_coordinates() {
        let source = ScreenArea {
            left: 100,
            top: 100,
            right: 900,
            bottom: 700,
        };
        let work = ScreenArea {
            left: -1600,
            top: -240,
            right: 0,
            bottom: 760,
        };
        let cursor = SignedPoint { x: -10, y: -230 };
        let scaled = ScreenArea {
            left: -1200,
            top: -240,
            right: 0,
            bottom: 660,
        };
        assert_eq!(
            placement(source, 96, work, 144, cursor, false),
            Some(scaled)
        );
        assert_eq!(placement(source, 96, work, 240, cursor, false), Some(work));
        assert_eq!(placement(source, 144, work, 96, cursor, true), Some(work));
    }
}
