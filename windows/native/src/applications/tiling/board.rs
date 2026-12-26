//! A tiling session owns visible frames, never HWNDs alone.
use lotus_core::fullscreen::{FullscreenCoverage, ScreenRect as Rect};
use lotus_core::settings::DockSettings;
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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Spacing {
    gap: u32,
    margin: u32,
    dock_height: u32,
    offset: u32,
    all_monitors: bool,
}

impl Spacing {
    pub fn new(settings: &DockSettings) -> Self {
        Self {
            gap: settings.tile_gap,
            margin: settings.tile_margin,
            dock_height: if settings.auto_hide_dock {
                0
            } else {
                settings.dock_height()
            },
            offset: settings.bottom_offset,
            all_monitors: settings.show_on_all_monitors,
        }
    }

    fn space(self, display: Display, scale: lotus_ui::geometry::DpiScale) -> Option<Space> {
        let mut work = display.work_area;
        // A fixed dock is centered in its strip. Count the existing top
        // gutter toward the margin only when this is our reserved strip.
        if self.dock_height > 0 && (display.is_primary() || self.all_monitors) {
            let layout = lotus_dock::appbar::AppBarLayout::new(
                display.bounds.into(),
                1,
                scale.physical(self.dock_height),
                self.offset,
                scale.dpi(),
            )
            .ok()?;
            if layout.reserved_rect().top == work.bottom {
                let gutter = layout.content_rect().top - work.bottom;
                work.bottom += gutter.min(scale.physical_i32(self.margin));
            }
        }
        Space::new(work.into(), scale.dpi(), self.gap, self.margin)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Monitor {
    pub display: Display,
    pub dpi: u32,
    pub space: Space,
}

impl Monitor {
    pub fn new(display: Display, gaps: Spacing) -> Option<Self> {
        let scale = display.dpi().ok()?;
        Some(Self {
            display,
            dpi: scale.dpi(),
            space: gaps.space(display, scale)?,
        })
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
pub(super) struct Boards {
    tiles: Vec<Board>,
    fills: Vec<Fill>,
}

struct Fill {
    key: Key,
    monitor: Monitor,
    original: Rect,
}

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

fn floating_area(frame: Frame, before: Frame, monitor: Monitor) -> Rect {
    // The release rectangle may be almost completely offscreen.
    let work = monitor.display.work_area;
    if before.display == monitor.display && !before.zoomed {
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
    }
}

impl Boards {
    fn original_fill(&self, frame: Frame) -> Option<Rect> {
        self.fills
            .iter()
            .find(|f| {
                f.key == frame.key
                    && f.monitor.display == frame.display
                    && f.monitor.space.area() == frame.visible
            })
            .map(|f| f.original)
    }

    // A fill floats over existing tiles, preserving the split tree underneath.
    pub fn fill(&mut self, frame: Frame, before: Frame, monitor: Monitor) {
        if !monitor.current()
            || !frame.foreground()
            || !frame.position(monitor.space.area())
        {
            return;
        }
        let original = self
            .original_fill(before)
            .filter(|_| before.display == monitor.display)
            .unwrap_or_else(|| floating_area(frame, before, monitor));
        self.detach(frame.key);
        self.fills.push(Fill {
            key: frame.key,
            monitor,
            original,
        });
    }

    pub fn plan(&self, frame: Frame, monitor: Monitor, target: Target) -> Option<Plan> {
        let empty = Layout::default();
        let layout = self
            .tiles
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
        self.tiles.iter().any(|b| b.owns(key))
    }

    pub fn vacancy(&self, frame: Frame) -> Option<(Monitor, Rect)> {
        let board = self.tiles.iter().find(|b| {
            b.monitor.display == frame.display
                && b.frames().contains(&(frame.key, frame.visible))
        })?;
        let slot = board.layout.vacancy(board.monitor.space, frame.key)?;
        Some((board.monitor, slot))
    }

    pub fn place(&mut self, frame: Frame, plan: Plan, before: Frame) -> Option<Rect> {
        let monitor = plan.monitor;
        let restore = self
            .original_fill(before)
            .filter(|_| before.display == monitor.display);
        self.tiles
            .retain_mut(|board| board.monitor == monitor || board.remove(frame.key));
        let idx = self
            .tiles
            .iter()
            .position(|b| b.monitor == monitor)
            .unwrap_or_else(|| {
                self.tiles.push(Board {
                    monitor,
                    layout: Layout::default(),
                    floating: Vec::new(),
                });
                self.tiles.len() - 1
            });
        let board = &mut self.tiles[idx];
        if !board.publish(monitor, plan.layout, Some(frame)) {
            self.tiles.swap_remove(idx);
            return None;
        } else if !board.owns(frame.key) {
            let original = restore.unwrap_or_else(|| floating_area(frame, before, monitor));
            board.floating.push((frame.key, original));
        }
        self.fills.retain(|f| f.key != frame.key);
        board.layout.vacancy(monitor.space, frame.key)
    }

    pub fn detach(&mut self, key: Key) {
        self.fills.retain(|f| f.key != key);
        self.tiles.retain_mut(|b| b.remove(key));
    }

    pub fn float(&mut self, frame: Frame) -> bool {
        let original = self
            .tiles
            .iter()
            .find(|b| {
                b.monitor.display == frame.display
                    && b.frames().contains(&(frame.key, frame.visible))
            })
            .and_then(|b| b.floating.iter().find(|(k, _)| *k == frame.key))
            .copied();
        if let Some(target) = self
            .original_fill(frame)
            .or_else(|| original.map(|(_, area)| area))
        {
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
        self.fills.retain(|f| f.key != before.key);
        self.tiles.retain_mut(|b| {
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
        gaps: Spacing,
        windows: &[lotus_core::window::WindowInfo],
        refresh: bool,
    ) {
        self.fills.retain(|f| {
            windows.iter().any(|w| w.key() == f.key) && (!refresh || f.monitor.current())
        });
        self.tiles.retain_mut(|board| {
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
            if !board.monitor.current() {
                return false;
            }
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
            let Some(monitor) = Monitor::new(board.monitor.display, gaps) else {
                return false;
            };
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
