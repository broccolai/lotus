use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use lotus_core::tiling::Zone;
use lotus_ui::geometry::DpiScale;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART, GetCursorPos, GetWindowPlacement,
    SW_MAXIMIZE, SetWindowPlacement, WINDOWPLACEMENT, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WPF_ASYNCWINDOWPLACEMENT,
};

use super::board::{Boards, Frame, Monitor, Plan, Target};
use super::preview::{Overlay, Palette, Picker, ZONES};
use crate::window::display::{ScreenArea, nearest_display_to_point};
use crate::window::interaction::post_runtime_continuation;

pub(super) static ESCAPES: AtomicU32 = AtomicU32::new(0);
thread_local! {
    // Never enter the layout engine from a reentrant WinEvent callback.
    // A newer boundary supersedes an undrained gesture rather than replaying it.
    static EVENT:Cell<Option<(HWND,bool)>> = const { Cell::new(None) };
}

pub(super) struct Listener(HWINEVENTHOOK);
impl Listener {
    pub fn start() -> Option<Self> {
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_MOVESIZESTART,
                EVENT_SYSTEM_MOVESIZEEND,
                None,
                Some(changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        (!hook.is_invalid()).then_some(Self(hook))
    }
    pub fn take() -> Option<(HWND, bool)> {
        EVENT.take()
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
        EVENT.set(None);
    }
}
unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    EVENT.set(Some((hwnd, event == EVENT_SYSTEM_MOVESIZESTART)));
    post_runtime_continuation();
}

pub(super) fn down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}
pub(super) fn cursor() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&raw mut p) }.ok()?;
    Some((p.x, p.y))
}

#[derive(PartialEq)]
pub(super) enum DropAction {
    Tile(Plan),
    Maximize(Monitor),
}

pub(super) struct Drag {
    pub before: Frame,
    restore: Option<WINDOWPLACEMENT>,
    cancel: u32,
    released: Option<Instant>,
    preview: Option<Overlay>,
    bar: Option<Picker>,
    shown: Option<DropAction>,
    palette: Palette,
}

impl Drag {
    pub fn start(before: Frame, palette: Palette) -> Option<Self> {
        (down(VK_LBUTTON) && before.foreground()).then(|| Self {
            before,
            restore: super::with_live_tracked_window(before.key, |hwnd| {
                let mut placement = WINDOWPLACEMENT {
                    length: u32::try_from(size_of::<WINDOWPLACEMENT>()).ok()?,
                    ..WINDOWPLACEMENT::default()
                };
                unsafe { GetWindowPlacement(hwnd, &raw mut placement) }.ok()?;
                Some(placement)
            })
            .flatten(),
            cancel: ESCAPES.load(Ordering::Relaxed),
            released: None,
            preview: None,
            bar: None,
            shown: None,
            palette,
        })
    }

    fn valid(&self) -> bool {
        self.cancel == ESCAPES.load(Ordering::Relaxed)
            && !down(VK_ESCAPE)
            && self.before.foreground()
    }

    fn moving(&self, now: Frame) -> bool {
        let a = ScreenArea::from(self.before.visible);
        let b = ScreenArea::from(now.visible);
        !now.zoomed
            && a != b
            && (self.before.zoomed
                || (a.width() == b.width() && a.height() == b.height())
                || (now.display != self.before.display
                    && a.top != b.top
                    && a.left != b.left))
    }

    fn destination(
        &mut self,
        boards: &Boards,
        gaps: (u32, u32),
        frame: Frame,
    ) -> Option<DropAction> {
        if down(VK_CONTROL) || !self.moving(frame) {
            self.bar = None;
            return None;
        }
        let point = cursor()?;
        let display = nearest_display_to_point(point.0, point.1).ok()?;
        let monitor = Monitor::new(display, gaps)?;
        let dpi = DpiScale::from_system(monitor.dpi);
        let px = |n| i32::try_from(dpi.physical(n)).unwrap_or_default();
        let (x, y) = point;
        let r = display.bounds;
        if !(r.left..r.right).contains(&x) || !(r.top..r.bottom).contains(&y) {
            return None;
        }
        let edge_point = drag_edge(r, display.work_area, point);
        let top = edge_point.1 - r.top;
        let dx = x.abs_diff(r.left.midpoint(r.right));
        let target = if down(VK_SHIFT) {
            self.bar = None;
            Target::Split(point)
        } else {
            if let Some(bar) = &self.bar
                && (y > bar.area.bottom.saturating_add(px(8))
                    || dx > dpi.physical(184)
                    || bar.work != display.work_area
                    || bar.dpi != dpi)
            {
                self.bar = None;
            }
            if self.bar.is_none() && top < px(14) && dx <= dpi.physical(150) {
                self.bar = Picker::new(display.work_area, dpi, self.palette, false);
            }
            if let Some(bar) = &mut self.bar {
                let index = bar.hit(point);
                bar.select(index)?;
                if let Some(i) = index {
                    return boards
                        .plan(frame, monitor, Target::Fixed(ZONES[i]))
                        .map(DropAction::Tile);
                }
                if top >= px(10) {
                    return None;
                }
            }
            let side = edge(r, edge_point, px(12), px(72));
            if side.is_none() && top < px(10) {
                return Some(DropAction::Maximize(monitor));
            }
            Target::Fixed(side?)
        };
        boards.plan(frame, monitor, target).map(DropAction::Tile)
    }

    pub fn tick(&mut self, boards: &Boards, gaps: (u32, u32)) -> bool {
        if !self.valid() {
            return false;
        }
        if !down(VK_LBUTTON) {
            // WinEvent END can follow button-up by a dispatch turn.
            self.preview = None;
            return self.released.get_or_insert_with(Instant::now).elapsed()
                < Duration::from_millis(180);
        }
        if self.released.is_some() {
            return false;
        }
        let Some(frame) = Frame::read(self.before.key) else {
            return false;
        };
        let action = self.destination(boards, gaps, frame);
        if action == self.shown {
            return true;
        }
        let (area, dpi) = match &action {
            Some(DropAction::Tile(plan)) => (ScreenArea::from(plan.area), plan.monitor.dpi),
            Some(DropAction::Maximize(m)) => (m.display.work_area, m.dpi),
            None => {
                self.preview = None;
                self.shown = None;
                return true;
            }
        };
        let Some(mut preview) = self.preview.take().or_else(|| Overlay::create(false))
        else {
            return false;
        };
        if preview
            .show(
                area,
                DpiScale::from_system(dpi),
                self.palette,
                Some(frame.key),
            )
            .is_none()
        {
            return false;
        }
        self.preview = Some(preview);
        self.shown = action;
        if let Some(bar) = &self.bar {
            bar.raise();
        }
        true
    }

    pub fn finish(
        &mut self,
        boards: &mut Boards,
        gaps: (u32, u32),
        after: Frame,
    ) -> Option<DropAction> {
        if down(VK_LBUTTON) || !self.valid() || self.before.key != after.key {
            return None;
        }
        if let Some(shown) = self.shown.take()
            && self.destination(boards, gaps, after).as_ref() == Some(&shown)
        {
            return Some(shown);
        }
        boards.manual(self.before, after);
        None
    }

    pub fn maximize(&self, after: Frame) -> bool {
        // A normal maximize at the end of the drag would remember the drop
        // position against the edge. Keep the original workspace coordinates
        // only on the same display. Across displays let Windows choose.
        let Some(mut placement) = self
            .restore
            .filter(|_| self.before.display == after.display)
        else {
            return super::show_window(after, SW_MAXIMIZE);
        };
        placement.flags = WPF_ASYNCWINDOWPLACEMENT;
        placement.showCmd = SW_MAXIMIZE.0.cast_unsigned();
        super::with_live_tracked_window(after.key, |hwnd| {
            Frame::from_hwnd(after.key, hwnd) == Some(after)
                && unsafe { SetWindowPlacement(hwnd, &raw const placement) }.is_ok()
        }) == Some(true)
    }
}

// During a system caption drag Windows can clip the pointer to rcWork. Treat
// its last reachable pixel as the edge, without moving the picker hit targets.
fn drag_edge(bounds: ScreenArea, work: ScreenArea, (x, y): (i32, i32)) -> (i32, i32) {
    let project = |p, start, end, lo, hi: i32| {
        if p <= start {
            lo
        } else if p >= end - 1 {
            hi - 1
        } else {
            p
        }
    };
    (
        project(x, work.left, work.right, bounds.left, bounds.right),
        project(y, work.top, work.bottom, bounds.top, bounds.bottom),
    )
}

fn edge(r: ScreenArea, (x, y): (i32, i32), reach: i32, corner: i32) -> Option<Zone> {
    let left = x - r.left;
    let right = r.right - x - 1;
    let top = y - r.top;
    let bottom = r.bottom - y - 1;
    let near = |a, b| (a < reach && b < corner) || (a < corner && b < reach);
    if near(left, top) {
        Some(Zone::TopLeft)
    } else if near(right, top) {
        Some(Zone::TopRight)
    } else if near(left, bottom) {
        Some(Zone::BottomLeft)
    } else if near(right, bottom) {
        Some(Zone::BottomRight)
    } else if r.height() > r.width()
        && (left < reach || right < reach)
        && top < r.height() / 3
    {
        Some(Zone::Top)
    } else if r.height() > r.width()
        && (left < reach || right < reach)
        && bottom < r.height() / 3
    {
        Some(Zone::Bottom)
    } else if left < reach {
        Some(Zone::Left)
    } else if right < reach {
        Some(Zone::Right)
    } else if bottom < reach {
        Some(Zone::Bottom)
    } else {
        None
    }
}

#[test]
fn caption_drag_reaches_the_edges_with_a_reserved_margin() {
    let bounds = ScreenArea {
        left: 0,
        top: 0,
        right: 1024,
        bottom: 768,
    };
    let work = ScreenArea {
        left: 12,
        top: 12,
        right: 1012,
        bottom: 692,
    };
    let at = |x, y| drag_edge(bounds, work, (x, y));
    assert_eq!(at(512, 12), at(512, 0));
    assert_eq!(at(512, 24), (512, 24));
    assert_eq!(edge(bounds, at(12, 365), 12, 72), Some(Zone::Left));
    assert_eq!(edge(bounds, at(1011, 365), 12, 72), Some(Zone::Right));
    assert_eq!(edge(bounds, at(1011, 12), 12, 72), Some(Zone::TopRight));
}

#[test]
fn portrait_sides_offer_stacks_without_losing_halves_or_corners() {
    for left in [-1440, 2560] {
        let r = ScreenArea {
            left,
            top: -572,
            right: left + 1440,
            bottom: 1988,
        };
        let at = |x, y| edge(r, (left + x, r.top + y), 12, 72);
        assert_eq!(at(0, 71), Some(Zone::TopLeft));
        assert_eq!(at(1439, 0), Some(Zone::TopRight));
        assert_eq!(at(0, 2559), Some(Zone::BottomLeft));
        assert_eq!(at(1439, 2488), Some(Zone::BottomRight));
        for x in [0, 1439] {
            assert_eq!(at(x, 72), Some(Zone::Top));
            assert_eq!(at(x, 852), Some(Zone::Top));
            assert_eq!(at(x, 1707), Some(Zone::Bottom));
            assert_eq!(at(x, 2487), Some(Zone::Bottom));
        }
        assert_eq!(at(0, 853), Some(Zone::Left));
        assert_eq!(at(1439, 1706), Some(Zone::Right));
        assert_eq!(at(12, 800), None);
        assert_eq!(at(720, 0), None);
    }
    let wide = ScreenArea {
        left: 0,
        top: 0,
        right: 2560,
        bottom: 1440,
    };
    assert_eq!(edge(wide, (0, 100), 12, 72), Some(Zone::Left));
}
