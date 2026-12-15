use std::cell::Cell;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART, GetCursorPos, IsZoomed,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

use super::{LEFT, RIGHT, post, rectangles};
use crate::platform::windows::display::{ScreenArea, nearest_display_to_point};

pub(super) const TOP_LEFT: u16 = 0x101;
pub(super) const TOP_RIGHT: u16 = 0x102;
pub(super) const BOTTOM_LEFT: u16 = 0x103;
pub(super) const BOTTOM_RIGHT: u16 = 0x104;
pub(super) const MAXIMIZE: u16 = 0x105;

thread_local! {
    static START: Cell<Option<(HWND, ScreenArea, bool)>> = const { Cell::new(None) };
    static RELEASE: Cell<Option<DropTarget>> = const { Cell::new(None) };
}

#[derive(Clone, Copy)]
pub(super) struct DropTarget {
    pub hwnd: HWND,
    pub key: u16,
    pub area: ScreenArea,
    pub before: ScreenArea,
}

pub(super) fn take(hwnd: HWND) -> Option<DropTarget> {
    RELEASE.take().filter(|target| target.hwnd == hwnd)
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
        START.set(None);
        RELEASE.set(None);
    }
}

unsafe extern "system" fn moved(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if event == EVENT_SYSTEM_MOVESIZESTART {
        START.set(None);
        if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } < 0
            && let Some((_, bounds)) = rectangles(hwnd)
        {
            START.set(Some((hwnd, bounds, unsafe { IsZoomed(hwnd) }.as_bool())));
        }
        return;
    }
    let Some((start, before, zoomed)) = START.take() else {
        return;
    };
    if start != hwnd || unsafe { IsZoomed(hwnd) }.as_bool() {
        return;
    }
    let Some((_, after)) = rectangles(hwnd) else {
        return;
    };
    // Moving and resizing share the same system events. Leave edge resizes alone.
    if before == after
        || !zoomed && (before.width() != after.width() || before.height() != after.height())
    {
        return;
    }
    if let Some((key, area)) = destination() {
        RELEASE.set(Some(DropTarget {
            hwnd,
            key,
            area,
            before: if zoomed {
                after
            } else {
                before
            },
        }));
        if !post(unsafe { GetCurrentThreadId() }, DROP, hwnd) {
            RELEASE.set(None);
        }
    }
}

fn destination() -> Option<(u16, ScreenArea)> {
    let mut cursor = POINT::default();
    if unsafe { GetCursorPos(&raw mut cursor) }.is_err() {
        return None;
    }
    let Ok(display) = nearest_display_to_point(cursor.x, cursor.y) else {
        return None;
    };
    let screen = display.bounds;
    let margin = display.dpi().map_or(8, |dpi| dpi.physical_i32(8));
    let left = cursor.x < screen.left + margin;
    let right = cursor.x >= screen.right - margin;
    let top = cursor.y < screen.top + margin;
    let bottom = cursor.y >= screen.bottom - margin;
    let key = match (left, right, top, bottom) {
        (true, _, true, _) => TOP_LEFT,
        (true, _, _, true) => BOTTOM_LEFT,
        (_, true, true, _) => TOP_RIGHT,
        (_, true, _, true) => BOTTOM_RIGHT,
        (true, _, _, _) => LEFT,
        (_, true, _, _) => RIGHT,
        (_, _, true, _) => MAXIMIZE,
        _ => return None,
    };
    Some((key, display.work_area))
}
