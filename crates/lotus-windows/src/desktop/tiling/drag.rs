use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use lotus_ui::geometry::DpiScale;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART, GUI_INMOVESIZE, GUITHREADINFO,
    GWL_STYLE, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetWindowLongW,
    IsIconic, IsZoomed, KillTimer, SetTimer, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WS_MAXIMIZEBOX, WS_THICKFRAME,
};

use super::placement::{self, Placement};
use super::preview::Preview;
use super::{LEFT, RIGHT, displays, post, rectangles};
use crate::platform::windows::display::{
    Display, ScreenArea, nearest_display, nearest_display_to_point,
};

pub(super) const TOP_LEFT: u16 = 0x101;
pub(super) const TOP_RIGHT: u16 = 0x102;
pub(super) const BOTTOM_LEFT: u16 = 0x103;
pub(super) const BOTTOM_RIGHT: u16 = 0x104;
pub(super) const MAXIMIZE: u16 = 0x105;
pub(super) const UPPER_HALF: u16 = 0x109;
pub(super) const LOWER_HALF: u16 = 0x10a;

static ESCAPES: AtomicU32 = AtomicU32::new(0);

pub(super) fn cancel() {
    ESCAPES.fetch_add(1, Ordering::Relaxed);
}

thread_local! {
    static ACTIVE: Cell<Option<Drag>> = const { Cell::new(None) };
    static RELEASE: Cell<Option<DropTarget>> = const { Cell::new(None) };
}

struct Drag {
    hwnd: HWND,
    thread: u32,
    before: ScreenArea,
    dpi: u32,
    zoomed: bool,
    escapes: u32,
    timer: usize,
    ended: Option<Instant>,
    preview: Option<Preview>,
}

impl Drop for Drag {
    fn drop(&mut self) {
        if self.timer != 0 {
            let _ = unsafe { KillTimer(None, self.timer) };
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct DropTarget {
    hwnd: HWND,
    escapes: u32,
    pub plan: Placement,
    pub before: ScreenArea,
    pub work: ScreenArea,
}

pub(super) fn take(hwnd: HWND) -> Option<DropTarget> {
    RELEASE.take().filter(|target| {
        target.hwnd == hwnd && target.escapes == ESCAPES.load(Ordering::Relaxed)
    })
}

pub(super) const DROP: u16 = 0x106;

pub(super) struct Listener(HWINEVENTHOOK);

impl Default for Listener {
    fn default() -> Self {
        // Out-of-context events are delivered to this UI thread by Windows.
        Self(unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_MOVESIZESTART,
                EVENT_SYSTEM_MOVESIZEEND,
                None,
                Some(moved),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { UnhookWinEvent(self.0) };
        }
        ACTIVE.set(None);
        RELEASE.set(None);
    }
}

unsafe extern "system" fn moved(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    thread: u32,
    _: u32,
) {
    if event == EVENT_SYSTEM_MOVESIZESTART {
        ACTIVE.set(None);
        RELEASE.set(None);
        if held()
            && eligible(hwnd)
            && displays::tracked(hwnd)
            && let Some((_, before)) = rectangles(hwnd)
        {
            ACTIVE.set(Some(Drag {
                hwnd,
                thread,
                before,
                dpi: monitor_dpi(hwnd),
                zoomed: unsafe { IsZoomed(hwnd) }.as_bool(),
                escapes: ESCAPES.load(Ordering::Relaxed),
                timer: unsafe { SetTimer(None, 0, 16, None) },
                ended: None,
                preview: None,
            }));
        }
        return;
    }

    let Some(drag) = ACTIVE.take() else {
        return;
    };
    if drag.hwnd != hwnd {
        ACTIVE.set(Some(drag));
        return;
    }
    if held() || !drag.valid() || unsafe { IsZoomed(hwnd) }.as_bool() {
        return;
    }
    let Some((_, after)) = rectangles(hwnd) else {
        return;
    };
    if after == drag.before || !drag.moving(after) {
        return;
    }
    if let Some((plan, work, _)) = destination(hwnd) {
        RELEASE.set(Some(DropTarget {
            hwnd,
            plan,
            work,
            escapes: drag.escapes,
            before: if drag.zoomed {
                after
            } else {
                drag.before
            },
        }));
        if !post(unsafe { GetCurrentThreadId() }, DROP, hwnd) {
            RELEASE.set(None);
        }
    }
}

fn eligible(hwnd: HWND) -> bool {
    unsafe {
        GetForegroundWindow() == hwnd
            && !IsIconic(hwnd).as_bool()
            && GetWindowLongW(hwnd, GWL_STYLE).cast_unsigned() & WS_THICKFRAME.0 != 0
    }
}

// DWM rectangles are physical even when a DPI-unaware app reports a fixed 96 DPI.
fn monitor_dpi(hwnd: HWND) -> u32 {
    nearest_display(hwnd)
        .and_then(Display::dpi)
        .map_or(0, DpiScale::dpi)
}

fn held() -> bool {
    unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) < 0 }
}

impl Drag {
    fn valid(&self) -> bool {
        self.escapes == ESCAPES.load(Ordering::Relaxed)
            && unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } >= 0
            && eligible(self.hwnd)
    }

    fn moving(&self, after: ScreenArea) -> bool {
        self.zoomed || move_size(self.before, after, self.dpi, || monitor_dpi(self.hwnd))
    }

    fn refresh(&mut self) -> bool {
        if !self.valid() {
            return false;
        }
        if !held() {
            // The button can go up before the out-of-context END notification.
            // Hide immediately, then expire if the owner never sends END.
            self.preview = None;
            return self.ended.get_or_insert_with(Instant::now).elapsed()
                < Duration::from_millis(150);
        }
        let mut info = GUITHREADINFO {
            cbSize: u32::try_from(size_of::<GUITHREADINFO>()).unwrap_or_default(),
            ..Default::default()
        };
        if self.ended.is_some()
            || unsafe { GetGUIThreadInfo(self.thread, &raw mut info) }.is_err()
            || !info.flags.contains(GUI_INMOVESIZE)
        {
            return false;
        }
        let Some((_, after)) = rectangles(self.hwnd) else {
            return false;
        };
        if after == self.before || unsafe { IsZoomed(self.hwnd) }.as_bool() {
            self.preview = None;
            return true;
        }
        if !self.moving(after) {
            return false;
        }
        if let Some((plan, work, dpi)) = destination(self.hwnd) {
            let area = match plan {
                Placement::Tile(area) => area,
                Placement::Maximize => work,
                _ => return false,
            };
            Preview::update(&mut self.preview, area, dpi);
        } else {
            self.preview = None;
        }
        true
    }
}

pub(super) fn tick(id: usize) -> bool {
    let Some(mut drag) = ACTIVE.take() else {
        return false;
    };
    let ours = drag.timer != 0 && drag.timer == id;
    if !ours || drag.refresh() {
        // Creating a popup can dispatch another WinEvent. A new gesture wins.
        ACTIVE.set(ACTIVE.take().or(Some(drag)));
    }
    ours
}

fn move_size(
    before: ScreenArea,
    after: ScreenArea,
    from: u32,
    destination_dpi: impl FnOnce() -> u32,
) -> bool {
    if before.width() == after.width() && before.height() == after.height() {
        return true;
    }
    let to = destination_dpi();
    let same = |a: i32, b: i32| {
        (i64::from(a) * i64::from(to) - i64::from(b) * i64::from(from)).abs()
            <= 2 * i64::from(from)
    };
    from != 0
        && to != 0
        && from != to
        && same(before.width(), after.width())
        && same(before.height(), after.height())
}

fn destination(hwnd: HWND) -> Option<(Placement, ScreenArea, DpiScale)> {
    let mut cursor = POINT::default();
    unsafe { GetCursorPos(&raw mut cursor) }.ok()?;
    let display = nearest_display_to_point(cursor.x, cursor.y).ok()?;
    let dpi = display.dpi().unwrap_or(DpiScale::from_system(0));
    let key = snap_key(display.bounds, cursor.x, cursor.y, dpi)?;
    if key == MAXIMIZE
        && unsafe { GetWindowLongW(hwnd, GWL_STYLE) }.cast_unsigned() & WS_MAXIMIZEBOX.0
            == 0
    {
        return None;
    }
    let work = display.work_area;
    Some((placement::plan(key, work, None, || None), work, dpi))
}

fn snap_key(screen: ScreenArea, x: i32, y: i32, dpi: DpiScale) -> Option<u16> {
    if !(screen.left..screen.right).contains(&x)
        || !(screen.top..screen.bottom).contains(&y)
    {
        return None;
    }

    let edge = dpi.physical_i32(8);
    let corner = dpi.physical_i32(48);
    let corner_width = corner.min(screen.width() / 4);
    let corner_height = corner.min(screen.height() / 4);
    let left = x - screen.left;
    let right = screen.right - 1 - x;
    let top = y - screen.top;
    let bottom = screen.bottom - 1 - y;

    // Each corner extends along both edge strips, leaving the interior inactive.
    let in_corner =
        |dx, dy| (dx < edge && dy < corner_height) || (dy < edge && dx < corner_width);
    if in_corner(left, top) {
        Some(TOP_LEFT)
    } else if in_corner(right, top) {
        Some(TOP_RIGHT)
    } else if in_corner(left, bottom) {
        Some(BOTTOM_LEFT)
    } else if in_corner(right, bottom) {
        Some(BOTTOM_RIGHT)
    } else if left < edge || right < edge {
        // Keep the middle third available for side-by-side windows. The outer
        // thirds stack windows without requiring a drag through the dock.
        let third = if screen.height() > screen.width() {
            screen.height() / 3
        } else {
            0
        };
        if top < third {
            Some(UPPER_HALF)
        } else if bottom < third {
            Some(LOWER_HALF)
        } else if left < edge {
            Some(LEFT)
        } else {
            Some(RIGHT)
        }
    } else if screen.height() > screen.width() && bottom < edge {
        Some(LOWER_HALF)
    } else if top < edge {
        Some(MAXIMIZE)
    } else {
        None
    }
}
