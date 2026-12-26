//! A tiling session owns visible frames, never HWNDs alone.
use lotus_core::fullscreen::{FullscreenCoverage, ScreenRect as Rect};
use lotus_core::tiling::{Layout, Space, Zone};
use lotus_core::window::TrackedWindowKey as Key;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsWindow, IsZoomed, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOOWNERZORDER, SWP_NOZORDER, SetWindowPos,
};

use super::super::placement::resizable_frame;
use super::super::window_tracker::{content_bounds, with_live_tracked_window};
use crate::window::display::{
    Display, ScreenArea, nearest_display, nearest_display_to_point,
};

// A game can keep its normal window styles when entering fullscreen.
// Check the actual client, including spanning clients, even for zoomed HWNDs.
pub(super) fn windowed_display(hwnd: HWND) -> Option<Display> {
    let display = nearest_display(hwnd).ok()?;
    let client = content_bounds(hwnd)?;
    windowed_client(client, display.bounds.into()).then_some(display)
}

fn windowed_client(client: Rect, monitor: Rect) -> bool {
    client.right > client.left
        && client.bottom > client.top
        && FullscreenCoverage::classify(client, monitor, false).is_none()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Frame {
    pub key: Key,
    pub display: Display,
    pub visible: Rect,
    pub zoomed: bool,
    outer: ScreenArea,
}

impl Frame {
    pub fn read(key: Key) -> Option<Self> {
        with_live_tracked_window(key, |hwnd| Self::from_hwnd(key, hwnd))?
    }

    pub(super) fn from_hwnd(key: Key, hwnd: HWND) -> Option<Self> {
        let outer = resizable_frame(hwnd)?;
        let display = windowed_display(hwnd)?;
        let mut frame = RECT::default();
        unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut frame).cast(),
                u32::try_from(size_of::<RECT>()).ok()?,
            )
            .ok()?;
        }
        let visible = ScreenArea::from(frame);
        let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
        if visible.width() <= 0 || visible.height() <= 0 {
            return None;
        }
        Some(Self {
            key,
            display,
            visible: visible.into(),
            outer,
            zoomed,
        })
    }

    pub fn foreground(self) -> bool {
        with_live_tracked_window(self.key, |hwnd| unsafe { GetForegroundWindow() == hwnd })
            == Some(true)
    }

    pub fn position(self, target: Rect) -> bool {
        if self.zoomed {
            return false;
        }
        if target == self.visible {
            return true;
        }
        // SetWindowPos works on the outer rectangle. Preserve each invisible
        // resize border individually so the gap between painted frames is exact.
        let delta = |n: i32, a: i32, b: i32| n.saturating_add(a.saturating_sub(b));
        let left = delta(target.left, self.outer.left, self.visible.left);
        let top = delta(target.top, self.outer.top, self.visible.top);
        let right = delta(target.right, self.outer.right, self.visible.right);
        let bottom = delta(target.bottom, self.outer.bottom, self.visible.bottom);
        with_live_tracked_window(self.key, |hwnd| {
            if Self::from_hwnd(self.key, hwnd) != Some(self) {
                return false;
            }
            unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    left,
                    top,
                    right.saturating_sub(left),
                    bottom.saturating_sub(top),
                    SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
                )
                .is_ok()
            }
        }) == Some(true)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Monitor {
    pub display: Display,
    pub dpi: u32,
    pub space: Space,
    workspace: ScreenArea,
}

impl Monitor {
    pub fn new(display: Display, gaps: (u32, u32)) -> Option<Self> {
        let scale = display.dpi().ok()?;
        let dpi = scale.dpi();
        let workspace = display.without_margin(scale.physical_i32(gaps.1));
        Some(Self {
            display,
            dpi,
            workspace,
            space: Space::new(workspace.into(), dpi, gaps.0, gaps.1)?,
        })
    }

    fn refreshed(self, gaps: (u32, u32)) -> Option<Self> {
        // A margin edit and its asynchronous work-area broadcast can arrive
        // in either order. Retain the board only on the same usable desktop.
        let bounds = self.display.bounds;
        let now = nearest_display_to_point(bounds.left, bounds.top).ok()?;
        if now == self.display && now.dpi().ok()?.dpi() == self.dpi {
            return Some(Self {
                space: Space::new(self.workspace.into(), self.dpi, gaps.0, gaps.1)?,
                ..self
            });
        }
        let mut previous = self.display;
        previous.work_area = now.work_area;
        let next = Self::new(now, gaps)?;
        (now == previous && next.workspace == self.workspace && next.dpi == self.dpi)
            .then_some(next)
    }

    fn current(self) -> bool {
        let work = self.display.work_area;
        nearest_display_to_point(work.left, work.top).is_ok_and(|d| {
            d == self.display && d.dpi().is_ok_and(|dpi| dpi.dpi() == self.dpi)
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Plan {
    pub monitor: Monitor,
    layout: Layout,
    pub area: Rect,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Target {
    Fixed(Zone),
    Split((i32, i32)),
}

#[derive(Default)]
pub(super) struct Boards(Vec<Board>);

struct Board {
    monitor: Monitor,
    layout: Layout,
    floating: Vec<(Key, Rect)>,
}

impl Board {
    fn frames(&self) -> Vec<(Key, Rect)> {
        self.layout.frames(self.monitor.space).unwrap_or_default()
    }

    fn owns(&self, key: Key) -> bool {
        self.floating.iter().any(|(k, _)| *k == key)
    }

    // Preflight every sibling. If an application refused the previous placement,
    // moved, went fullscreen or switched desktop, stop managing this layout.
    fn publish(&mut self, monitor: Monitor, next: Layout, source: Option<Frame>) -> bool {
        if !monitor.current() {
            return false;
        }
        let Some(frames) = next.frames(monitor.space) else {
            return false;
        };
        let old = self.frames();
        let mut changes = Vec::new();
        for &(key, target) in &frames {
            let Some(now) = Frame::read(key) else {
                return false;
            };
            if now.zoomed {
                return false;
            }
            if let Some(pressed) = source.filter(|s| s.key == key) {
                if now != pressed || !pressed.foreground() {
                    return false;
                }
            } else if now.display != monitor.display || !old.contains(&(key, now.visible)) {
                return false;
            }
            if now.visible != target {
                changes.push((now, target));
            }
        }
        changes.sort_unstable_by_key(|(frame, _)| Some(*frame) != source);
        for (frame, target) in changes {
            if !frame.position(target) {
                return false;
            }
        }
        self.floating
            .retain(|(k, _)| frames.iter().any(|(member, _)| member == k));
        self.monitor = monitor;
        self.layout = next;
        true
    }

    fn remove(&mut self, key: Key) -> bool {
        let mut next = self.layout.clone();
        !next.remove(key) || (!next.is_empty() && self.publish(self.monitor, next, None))
    }
}

impl Boards {
    pub fn plan(&self, frame: Frame, monitor: Monitor, target: Target) -> Option<Plan> {
        let empty = Layout::default();
        let layout = self
            .0
            .iter()
            .find(|b| b.monitor == monitor)
            .map_or(&empty, |b| &b.layout);
        let (layout, area) = match target {
            Target::Fixed(zone) => layout.snapped(monitor.space, frame.key, zone)?,
            Target::Split(point) => layout.dropped(monitor.space, frame.key, point)?,
        };
        Some(Plan {
            monitor,
            layout,
            area,
        })
    }

    pub fn owns(&self, key: Key) -> bool {
        self.0.iter().any(|b| b.owns(key))
    }

    pub fn vacancy(&self, frame: Frame) -> Option<(Monitor, Rect)> {
        let board = self.0.iter().find(|b| {
            b.monitor.display == frame.display
                && b.frames().contains(&(frame.key, frame.visible))
        })?;
        let slot = board.layout.vacancy(board.monitor.space, frame.key)?;
        Some((board.monitor, slot))
    }

    pub fn place(&mut self, frame: Frame, plan: Plan, before: Frame) -> Option<Rect> {
        let monitor = plan.monitor;
        self.0
            .retain_mut(|board| board.monitor == monitor || board.remove(frame.key));
        let idx = self
            .0
            .iter()
            .position(|b| b.monitor == monitor)
            .unwrap_or_else(|| {
                self.0.push(Board {
                    monitor,
                    layout: Layout::default(),
                    floating: Vec::new(),
                });
                self.0.len() - 1
            });
        let board = &mut self.0[idx];
        if !board.publish(monitor, plan.layout, Some(frame)) {
            self.0.swap_remove(idx);
            return None;
        } else if !board.owns(frame.key) {
            // The release rectangle may be almost completely offscreen.
            let work = monitor.display.work_area;
            let original = if before.display == monitor.display && !before.zoomed {
                before.visible
            } else {
                let size = ScreenArea::from(frame.visible);
                let w = size.width().min(work.width());
                let h = size.height().min(work.height());
                let (left, top) = work.centered_origin(w, h);
                Rect {
                    left,
                    top,
                    right: left + w,
                    bottom: top + h,
                }
            };
            board.floating.push((frame.key, original));
        }
        board.layout.vacancy(monitor.space, frame.key)
    }

    pub fn detach(&mut self, key: Key) {
        self.0.retain_mut(|b| b.remove(key));
    }

    pub fn float(&mut self, frame: Frame) -> bool {
        let original = self
            .0
            .iter()
            .find(|b| {
                b.monitor.display == frame.display
                    && b.frames().contains(&(frame.key, frame.visible))
            })
            .and_then(|b| b.floating.iter().find(|(k, _)| *k == frame.key))
            .copied();
        if let Some((_, target)) = original {
            if frame.position(target) {
                self.detach(frame.key);
            }
            return true;
        }
        false
    }

    pub fn manual(&mut self, before: Frame, after: Frame) {
        if before == after {
            return;
        }
        self.0.retain_mut(|b| {
            if !b.owns(before.key) {
                return true;
            }
            if before.display == after.display
                && !after.zoomed
                && b.frames().contains(&(before.key, before.visible))
                && let Some(next) =
                    b.layout.resized(b.monitor.space, before.key, after.visible)
            {
                return b.publish(b.monitor, next, Some(after));
            }
            b.remove(before.key)
        });
    }

    pub fn reconcile(
        &mut self,
        gaps: (u32, u32),
        windows: &[lotus_core::window::WindowInfo],
        refresh: bool,
    ) {
        self.0.retain_mut(|board| {
            // Most tracker revisions are title changes. Do not probe the desktop
            // while the same windows are still present on an unchanged topology.
            if !refresh
                && board
                    .floating
                    .iter()
                    .all(|(key, _)| windows.iter().any(|w| w.key() == *key))
            {
                return true;
            }
            let Some(monitor) = board.monitor.refreshed(gaps) else {
                return false;
            };
            let mut next = board.layout.clone();
            for &(key, _) in &board.floating {
                // Hidden, minimized or on another virtual desktop is not closed.
                let hwnd = HWND(std::ptr::with_exposed_provenance_mut(
                    usize::try_from(key.id.get()).unwrap_or_default(),
                ));
                if !unsafe { IsWindow(Some(hwnd)) }.as_bool()
                    || windows.iter().any(|w| w.id == key.id && w.key() != key)
                {
                    next.remove(key);
                }
            }
            if next == board.layout && board.monitor == monitor {
                return true;
            }
            !next.is_empty() && board.publish(monitor, next, None)
        });
    }
}

#[test]
fn fullscreen_clients_are_protected_even_with_normal_window_styles() {
    let monitor = Rect {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1080,
    };
    for client in [
        monitor,
        Rect {
            right: 1920,
            ..monitor
        },
        Rect {
            top: 1,
            bottom: 1079,
            ..monitor
        },
        Rect {
            bottom: 0,
            ..monitor
        },
    ] {
        assert!(!windowed_client(client, monitor));
    }
    // A maximized app limited to the work area can still be snapped.
    assert!(windowed_client(
        Rect {
            bottom: 1016,
            ..monitor
        },
        monitor
    ));
}
