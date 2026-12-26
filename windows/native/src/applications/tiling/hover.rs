//! Sample on the existing input heartbeat. Probe a stationary caption once.
//! The application decides what counts as its maximize button, asynchronously.
use std::cell::Cell;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetForegroundWindow, GetWindowLongW, HTMAXBUTTON, SendMessageCallbackW,
    WM_NCHITTEST, WS_MAXIMIZEBOX, WindowFromPoint,
};

use super::preview::Picker;
use super::{Frame, WindowTracker, drag, tracked};

thread_local! {
    static REQUEST: Cell<usize> = const { Cell::new(0) };
    static HIT: Cell<Option<usize>> = const { Cell::new(None) };
}

unsafe extern "system" fn hit_test(_: HWND, _: u32, token: usize, result: LRESULT) {
    if token == REQUEST.get() && u32::try_from(result.0) == Ok(HTMAXBUTTON) {
        HIT.set(Some(token));
    }
}

fn request(hwnd: HWND, (x, y): (i32, i32)) -> Option<usize> {
    let x = i16::try_from(x).ok()?.cast_unsigned();
    let y = i16::try_from(y).ok()?.cast_unsigned();
    let point = u32::from(x) | (u32::from(y) << 16);
    let token = REQUEST.get().wrapping_add(1);
    REQUEST.set(token);
    HIT.set(None);
    // Only a scalar generation crosses the message boundary. The callback
    // runs on this thread and cannot dereference expired gesture state.
    unsafe {
        SendMessageCallbackW(
            hwnd,
            WM_NCHITTEST,
            WPARAM(0),
            LPARAM(isize::try_from(point.cast_signed()).ok()?),
            Some(hit_test),
            token,
        )
    }
    .ok()?;
    Some(token)
}

#[derive(Default)]
pub(super) struct Hover {
    dwell: Option<Dwell>,
}

struct Dwell {
    point: (i32, i32),
    hwnd: HWND,
    since: Instant,
    checked: bool,
    pending: Option<(Frame, usize)>,
    cancel: u32,
}

impl Hover {
    pub fn reset(&mut self) {
        self.dwell = None;
    }

    pub fn sample(&mut self, tracker: &WindowTracker) -> Option<(Frame, Anchor)> {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_invalid() || drag::down(VK_LBUTTON) || drag::down(VK_RBUTTON) {
            self.reset();
            return None;
        }
        let point = drag::cursor()?;
        let cancel = drag::ESCAPES.load(Ordering::Relaxed);
        if self
            .dwell
            .as_ref()
            .is_none_or(|d| d.hwnd != hwnd || d.point != point)
        {
            self.dwell = Some(Dwell {
                point,
                hwnd,
                since: Instant::now(),
                checked: false,
                pending: None,
                cancel,
            });
            return None;
        }
        let d = self.dwell.as_mut()?;
        if d.cancel != cancel || d.since.elapsed() < Duration::from_millis(330) {
            return None;
        }
        let (x, y) = point;
        if !d.checked {
            d.checked = true;
            let frame = tracked(tracker, hwnd)?;
            let band = frame.display.dpi().ok()?.physical_i32(72);
            if y < frame.visible.top
                || y >= frame.visible.top + band
                || unsafe { GetWindowLongW(hwnd, GWL_STYLE) }.cast_unsigned()
                    & WS_MAXIMIZEBOX.0
                    == 0
                || unsafe { WindowFromPoint(POINT { x, y }) } != hwnd
            {
                return None;
            }
            d.pending = Some((frame, request(hwnd, point)?));
        }
        let (frame, token) = d.pending?;
        if d.since.elapsed() > Duration::from_millis(800) || HIT.take() != Some(token) {
            return None;
        }
        d.pending = None;
        if unsafe { WindowFromPoint(POINT { x, y }) } != hwnd
            || Frame::read(frame.key) != Some(frame)
        {
            return None;
        }
        Some((
            frame,
            Anchor {
                point,
                cancel,
                last_inside: Instant::now(),
            },
        ))
    }
}

pub(super) struct Anchor {
    pub point: (i32, i32),
    cancel: u32,
    last_inside: Instant,
}

impl Anchor {
    pub fn expired(&mut self, panel: &Picker) -> bool {
        let Some((x, y)) = drag::cursor() else {
            return true;
        };
        let r = panel.area;
        let margin = panel.dpi.physical_i32(24);
        let inside = (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y);
        if drag::ESCAPES.load(Ordering::Relaxed) != self.cancel
            || drag::down(VK_RBUTTON)
            || (!inside && drag::down(VK_LBUTTON))
        {
            return true;
        }
        if inside
            || (x.abs_diff(self.point.0) <= margin.cast_unsigned()
                && y.abs_diff(self.point.1) <= margin.cast_unsigned())
        {
            self.last_inside = Instant::now();
        }
        self.last_inside.elapsed() > Duration::from_millis(225)
    }
}
