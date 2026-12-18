//! Standalone shell actions. Placement changes run on the UI thread.
//! Always revalidate the tracked foreground window before changing placement.
mod displays;
mod drag;
mod placement;
mod preview;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use lotus_core::window::TrackedWindowKey;
use placement::Placement;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetForegroundWindow, GetWindowLongW, GetWindowRect, IsIconic, IsZoomed,
    PostThreadMessageW, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindowAsync, WM_DISPLAYCHANGE,
    WM_TIMER, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_THICKFRAME,
};

use crate::interaction::NativeMessage;
use crate::messages::DESKTOP_SHORTCUT;
use crate::platform::windows::display::{
    ScreenArea, nearest_display, nearest_display_to_point,
};
use crate::window_tracker::{WindowTracker, with_live_tracked_window};

const LEFT: u16 = 0x25;
const UP: u16 = 0x26;
const RIGHT: u16 = 0x27;
const DOWN: u16 = 0x28;
const DESKTOP: u16 = 0x44;
const FILES: u16 = 0x45;
pub(crate) const SNIP: u16 = 0x53;

pub(crate) fn post_shortcut(thread: u32, key: u16, shift: bool) -> bool {
    let hwnd = unsafe { GetForegroundWindow() };
    let action = match (key, shift) {
        (DESKTOP | FILES, false) | (SNIP, true) => key,
        (LEFT | RIGHT, _) | (UP | DOWN, false) => {
            let Some(action) = displays::supported(hwnd, key, shift) else {
                return false;
            };
            action
        }
        _ => return false,
    };
    post(thread, action, hwnd)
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
    Snip,
    ShowDesktop,
    Files,
    Arranged,
}

#[derive(Default)]
pub struct Tiling {
    _drag: drag::Listener,
    catalog: displays::Catalog,
    pending: Option<(TrackedWindowKey, u16, Instant)>,
    journal: HashMap<TrackedWindowKey, (ScreenArea, ScreenArea)>,
}

impl Tiling {
    pub(crate) fn cancel_drag() {
        drag::cancel();
    }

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
        self.catalog.refresh(tracker, msg.id() == WM_DISPLAYCHANGE);
        if msg.is_thread_message() && msg.id() == WM_TIMER && drag::tick(msg.parameter()) {
            return Some(DesktopAction::Arranged);
        }
        if !msg.is_thread_message() || msg.id() != DESKTOP_SHORTCUT {
            return None;
        }
        self.pending = None;
        let key = u16::try_from(msg.parameter()).ok()?;
        match key {
            SNIP => return Some(DesktopAction::Snip),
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

        let before = drop_target.map_or(visible, |target| target.before);
        let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
        let previous = self
            .journal
            .get(&window)
            .copied()
            .filter(|(_, target)| near(*target, before));
        if matches!(key, displays::MOVE_LEFT | displays::MOVE_RIGHT) {
            let Some(next) = displays::adjacent(display, key) else {
                return;
            };
            let map = |rect| placement::transfer(rect, display.work_area, next.work_area);
            let moved = if zoomed {
                displays::maximize_on(hwnd, display, next)
            } else {
                position(hwnd, outer, visible, map(visible))
            };
            if moved
                && let Some((original, tile)) = self.journal.get_mut(&window)
                && (zoomed || near(*tile, visible))
            {
                *original = map(*original);
                *tile = map(*tile);
            }
            return;
        }
        if zoomed {
            if matches!(key, LEFT | RIGHT | DOWN)
                && unsafe { ShowWindowAsync(hwnd, SW_RESTORE) }.as_bool()
                && key != DOWN
            {
                self.pending = Some((window, key, Instant::now()));
            }
            return;
        }
        let area = display.work_area;
        let original = previous.map_or(before, |(first, _)| first);
        let plan = if let Some(target) = drop_target {
            target.plan
        } else {
            placement::plan(key, area, previous.map(|(_, target)| target), || {
                let displays = crate::platform::windows::display::all_displays().ok()?;
                placement::neighbor(area, key, displays.iter().map(|d| d.work_area))
            })
        };
        match plan {
            Placement::Maximize if style & WS_MAXIMIZEBOX.0 != 0 => {
                if let Some(target) = drop_target.filter(|t| t.work != area) {
                    if let Ok(displays) = crate::platform::windows::display::all_displays()
                        && let Some(next) =
                            displays.into_iter().find(|d| d.work_area == target.work)
                    {
                        displays::maximize_on(hwnd, display, next);
                    }
                } else {
                    let _ = unsafe { ShowWindowAsync(hwnd, SW_MAXIMIZE) };
                }
            }
            Placement::Minimize if style & WS_MINIMIZEBOX.0 != 0 => {
                let _ = unsafe { ShowWindowAsync(hwnd, SW_MINIMIZE) };
            }
            Placement::Restore if position(hwnd, outer, visible, original) => {
                self.journal.remove(&window);
            }
            Placement::Tile(target) if position(hwnd, outer, visible, target) => {
                self.journal.insert(window, (original, target));
            }
            _ => {}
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
    let scale = border_scale(hwnd, target);
    let border = |pixels: i32| {
        let Some((from, to)) = scale else {
            return pixels;
        };
        let scaled = (i64::from(pixels.unsigned_abs()) * i64::from(to)
            + i64::from(from / 2))
            / i64::from(from);
        i32::try_from(scaled).map_or(pixels, |n| n * pixels.signum())
    };
    let left = target.left + border(outer.left - visible.left);
    let top = target.top + border(outer.top - visible.top);
    let right = target.right + border(outer.right - visible.right);
    let bottom = target.bottom + border(outer.bottom - visible.bottom);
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

// Predict the invisible frame at the destination without a second corrective move.
fn border_scale(hwnd: HWND, target: ScreenArea) -> Option<(u32, u32)> {
    let source = nearest_display(hwnd).ok()?;
    let destination = nearest_display_to_point(
        target.left.midpoint(target.right),
        target.top.midpoint(target.bottom),
    )
    .ok()?;
    if source == destination {
        return None;
    }
    Some((source.dpi().ok()?.dpi(), destination.dpi().ok()?.dpi()))
}
