//! Keep monitor enumeration and window tracking off the low-level hook thread.
use std::sync::Mutex;

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetWindowLongW, GetWindowPlacement, IsIconic,
    SetWindowPlacement, WINDOWPLACEMENT, WPF_ASYNCWINDOWPLACEMENT, WS_EX_TOOLWINDOW,
    WS_THICKFRAME,
};

use super::{LEFT, RIGHT, ScreenArea, placement};
use crate::platform::windows::display::{Display, all_displays, nearest_display};
use crate::window_tracker::WindowTracker;

pub(super) const MOVE_LEFT: u16 = 0x107;
pub(super) const MOVE_RIGHT: u16 = 0x108;

#[derive(Default)]
struct Shortcuts {
    windows: Vec<usize>,
    areas: Vec<ScreenArea>,
}

static AVAILABLE: Mutex<Shortcuts> = Mutex::new(Shortcuts {
    windows: Vec::new(),
    areas: Vec::new(),
});

#[derive(Default)]
pub(super) struct Catalog {
    revision: Option<u64>,
}

impl Catalog {
    pub fn refresh(&mut self, tracker: &WindowTracker, display_changed: bool) {
        let revision = tracker.window_revision();
        if self.revision == Some(revision) && !display_changed {
            return;
        }
        let areas = (display_changed || self.revision.is_none()).then(|| {
            all_displays()
                .unwrap_or_default()
                .iter()
                .map(|d| d.work_area)
                .collect()
        });
        let windows = tracker
            .current_windows()
            .iter()
            .filter_map(|w| usize::try_from(w.id.get()).ok())
            .collect();
        if let Ok(mut snapshot) = AVAILABLE.lock() {
            snapshot.windows = windows;
            if let Some(areas) = areas {
                snapshot.areas = areas;
            }
            self.revision = Some(revision);
        }
    }
}

impl Drop for Catalog {
    fn drop(&mut self) {
        if let Ok(mut snapshot) = AVAILABLE.lock() {
            *snapshot = Shortcuts::default();
        }
    }
}

pub(super) fn tracked(hwnd: HWND) -> bool {
    AVAILABLE
        .try_lock()
        .is_ok_and(|snapshot| snapshot.windows.contains(&hwnd.0.addr()))
}

pub(super) fn supported(hwnd: HWND, key: u16, shift: bool) -> Option<u16> {
    if hwnd.is_invalid()
        || !tracked(hwnd)
        || unsafe { IsIconic(hwnd) }.as_bool()
        || unsafe { GetWindowLongW(hwnd, GWL_STYLE) }.cast_unsigned() & WS_THICKFRAME.0 == 0
    {
        return None;
    }
    if !shift {
        return Some(key);
    }
    let action = match key {
        LEFT => MOVE_LEFT,
        RIGHT => MOVE_RIGHT,
        _ => return None,
    };
    let area = nearest_display(hwnd).ok()?.work_area;
    let snapshot = AVAILABLE.try_lock().ok()?;
    placement::neighbor(area, key, snapshot.areas.iter().copied())?;
    Some(action)
}

pub(super) fn adjacent(source: Display, key: u16) -> Option<Display> {
    let displays = all_displays().ok()?;
    let direction = if key == MOVE_LEFT {
        LEFT
    } else {
        RIGHT
    };
    let work = placement::neighbor(
        source.work_area,
        direction,
        displays.iter().map(|d| d.work_area),
    )?;
    displays.into_iter().find(|d| d.work_area == work)
}

// WINDOWPLACEMENT uses workspace coordinates for ordinary top-level windows.
// Moving the restore rectangle and keeping showCmd avoids a restore/maximize flash.
pub(super) fn maximize_on(hwnd: HWND, source: Display, destination: Display) -> bool {
    let mut state = WINDOWPLACEMENT {
        length: u32::try_from(size_of::<WINDOWPLACEMENT>()).unwrap_or_default(),
        ..Default::default()
    };
    if unsafe { GetWindowPlacement(hwnd, &raw mut state) }.is_err() {
        return false;
    }
    let tool = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) }.cast_unsigned()
        & WS_EX_TOOLWINDOW.0
        != 0;
    let workspace = |display: Display| {
        let work = display.work_area;
        if tool {
            work
        } else {
            ScreenArea {
                left: display.bounds.left,
                top: display.bounds.top,
                right: display.bounds.left + work.width(),
                bottom: display.bounds.top + work.height(),
            }
        }
    };
    let target = placement::transfer(
        state.rcNormalPosition.into(),
        workspace(source),
        workspace(destination),
    );
    state.rcNormalPosition = RECT {
        left: target.left,
        top: target.top,
        right: target.right,
        bottom: target.bottom,
    };
    state.ptMaxPosition = POINT { x: -1, y: -1 };
    state.flags |= WPF_ASYNCWINDOWPLACEMENT;
    state.showCmd = windows::Win32::UI::WindowsAndMessaging::SW_MAXIMIZE
        .0
        .cast_unsigned();
    unsafe { SetWindowPlacement(hwnd, &raw const state) }.is_ok()
}
