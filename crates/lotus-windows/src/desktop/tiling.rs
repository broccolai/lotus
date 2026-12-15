//! Standalone shell actions. Input callbacks only post to Lotus's UI thread.
//! Always revalidate the tracked foreground window before changing placement.
mod drag;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use lotus_core::window::TrackedWindowKey;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetForegroundWindow, GetWindowLongW, GetWindowRect, IsIconic, IsZoomed,
    PostThreadMessageW, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindowAsync, WS_MAXIMIZEBOX,
    WS_MINIMIZEBOX, WS_THICKFRAME,
};

use crate::interaction::NativeMessage;
use crate::messages::DESKTOP_SHORTCUT;
use crate::platform::windows::display::{ScreenArea, nearest_display};
use crate::window_tracker::{WindowTracker, with_live_tracked_window};

const LEFT: u16 = 0x25;
const UP: u16 = 0x26;
const RIGHT: u16 = 0x27;
const DOWN: u16 = 0x28;
const DESKTOP: u16 = 0x44;
const FILES: u16 = 0x45;

pub(crate) fn post_shortcut(thread: u32, key: u16) -> bool {
    if !matches!(key, LEFT | RIGHT | UP | DOWN | DESKTOP | FILES) {
        return false;
    }
    post(thread, key, unsafe { GetForegroundWindow() })
}

fn post(thread: u32, key: u16, window: HWND) -> bool {
    unsafe {
        PostThreadMessageW(
            thread,
            DESKTOP_SHORTCUT,
            WPARAM(usize::from(key)),
            LPARAM(window.0.addr().cast_signed()),
        )
        .is_ok()
    }
}

pub enum DesktopAction {
    ShowDesktop,
    Files,
    Arranged,
}

#[derive(Default)]
pub struct Tiling {
    _drag: drag::Listener,
    pending: Option<(TrackedWindowKey, u16, Instant)>,
    journal: HashMap<TrackedWindowKey, (ScreenArea, ScreenArea)>,
}

impl Tiling {
    pub fn new() -> Self {
        Self::default()
    }

    // Restore is asynchronous across UI threads. Wait for the normal frame
    // before measuring resize borders and recording the user's original bounds.
    pub fn finish_restore(&mut self) {
        let Some((window, key, since)) = self.pending.take() else {
            return;
        };
        if since.elapsed() > Duration::from_millis(750) {
            return;
        }
        with_live_tracked_window(window, |hwnd| {
            if unsafe { GetForegroundWindow() } != hwnd
                || unsafe { IsIconic(hwnd) }.as_bool()
            {
                return;
            }
            if unsafe { IsZoomed(hwnd) }.as_bool() {
                self.pending = Some((window, key, since));
            } else {
                self.arrange(window, hwnd, key);
            }
        });
    }

    pub fn handle(
        &mut self,
        msg: &NativeMessage,
        tracker: &WindowTracker,
    ) -> Option<DesktopAction> {
        if !msg.is_thread_message() || msg.id() != DESKTOP_SHORTCUT {
            return None;
        }
        self.pending = None;
        let key = u16::try_from(msg.parameter()).ok()?;
        match key {
            DESKTOP => return Some(DesktopAction::ShowDesktop),
            FILES => return Some(DesktopAction::Files),
            _ => {}
        }
        let target = msg.data().cast_unsigned();
        let windows = tracker.current_windows();
        let window = windows
            .iter()
            .find(|w| usize::try_from(w.id.get()) == Ok(target))?
            .key();
        self.journal
            .retain(|k, _| windows.iter().any(|w| w.key() == *k));
        with_live_tracked_window(window, |hwnd| {
            if unsafe { GetForegroundWindow() } == hwnd
                && !unsafe { IsIconic(hwnd) }.as_bool()
            {
                self.arrange(window, hwnd, key);
            }
        });
        Some(DesktopAction::Arranged)
    }

    fn arrange(&mut self, window: TrackedWindowKey, hwnd: HWND, key: u16) {
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) }.cast_unsigned();
        if style & WS_THICKFRAME.0 == 0 {
            return;
        }
        let Ok(display) = nearest_display(hwnd) else {
            return;
        };
        let Some((outer, visible)) = rectangles(hwnd) else {
            return;
        };
        let drop_target = if key == drag::DROP {
            let Some(target) = drag::take(hwnd) else {
                return;
            };
            Some(target)
        } else {
            None
        };
        let key = drop_target.map_or(key, |target| target.key);
        let before = drop_target.map_or(visible, |target| target.before);
        let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
        let previous = self
            .journal
            .get(&window)
            .copied()
            .filter(|(_, target)| near(*target, before));
        if zoomed {
            if matches!(key, LEFT | RIGHT | DOWN)
                && unsafe { ShowWindowAsync(hwnd, SW_RESTORE) }.as_bool()
                && key != DOWN
            {
                self.pending = Some((window, key, Instant::now()));
            }
            return;
        }
        if key == DOWN && previous.is_none() {
            if style & WS_MINIMIZEBOX.0 != 0 {
                let _ = unsafe { ShowWindowAsync(hwnd, SW_MINIMIZE) };
            }
            return;
        }
        let area = drop_target.map_or(display.work_area, |target| target.area);
        let mut target = area;
        let mid_x = area.left.midpoint(area.right);
        let mid_y = area.top.midpoint(area.bottom);
        let original = previous.map_or(before, |(first, _)| first);
        match key {
            LEFT | drag::TOP_LEFT | drag::BOTTOM_LEFT => target.right = mid_x,
            RIGHT | drag::TOP_RIGHT | drag::BOTTOM_RIGHT => target.left = mid_x,
            UP if previous.is_some() && visible.height() == area.height() => {
                target = visible;
                target.bottom = mid_y;
            }
            UP | drag::MAXIMIZE => {
                if style & WS_MAXIMIZEBOX.0 != 0 {
                    let _ = unsafe { ShowWindowAsync(hwnd, SW_MAXIMIZE) };
                }
                return;
            }
            DOWN => {
                target = original;
            }
            _ => return,
        }
        match key {
            drag::TOP_LEFT | drag::TOP_RIGHT => target.bottom = mid_y,
            drag::BOTTOM_LEFT | drag::BOTTOM_RIGHT => target.top = mid_y,
            _ => {}
        }
        if position(hwnd, outer, visible, target) {
            if key == DOWN {
                self.journal.remove(&window);
            } else {
                self.journal.insert(window, (original, target));
            }
        }
    }
}

fn near(a: ScreenArea, b: ScreenArea) -> bool {
    [
        a.left.abs_diff(b.left),
        a.right.abs_diff(b.right),
        a.top.abs_diff(b.top),
        a.bottom.abs_diff(b.bottom),
    ]
    .into_iter()
    .all(|n| n <= 2)
}

fn rectangles(hwnd: HWND) -> Option<(ScreenArea, ScreenArea)> {
    let mut outer = RECT::default();
    unsafe { GetWindowRect(hwnd, &raw mut outer) }.ok()?;
    let mut frame = outer;
    // DWM excludes invisible resize borders, which vary by monitor and window.
    let _ = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut frame).cast(),
            u32::try_from(size_of::<RECT>()).ok()?,
        )
    };
    Some((outer.into(), frame.into()))
}

fn position(
    hwnd: HWND,
    outer: ScreenArea,
    visible: ScreenArea,
    target: ScreenArea,
) -> bool {
    let left = target.left + (outer.left - visible.left);
    let top = target.top + (outer.top - visible.top);
    let right = target.right + (outer.right - visible.right);
    let bottom = target.bottom + (outer.bottom - visible.bottom);
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            left,
            top,
            right - left,
            bottom - top,
            SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .is_ok()
    }
}
