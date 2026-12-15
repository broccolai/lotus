use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    SET_WINDOW_POS_FLAGS, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowPos,
};

use super::discovery::visible_window_rect;
use crate::platform::windows::display::{ScreenArea, nearest_display_to_point};
use crate::shell_bridge::ShellBridgeLease;

const WINDOW_SETTLE_TIMEOUT: Duration = Duration::from_millis(400);
const WINDOW_SETTLE_RETRY: Duration = Duration::from_millis(16);
const REQUIRED_STABLE_SAMPLES: u8 = 5;
const EDGE_INSET_DIP: i32 = 12;

#[derive(Clone, Copy)]
pub(super) struct PlacementOutcome {
    pub discovery_wait: Duration,
    pub bridge_configuration: Duration,
    pub positioning: Duration,
    pub timed_out: bool,
    pub success: bool,
}

impl PlacementOutcome {
    pub(super) const fn cancelled(discovery_wait: Duration) -> Self {
        Self {
            discovery_wait,
            bridge_configuration: Duration::ZERO,
            positioning: Duration::ZERO,
            timed_out: false,
            success: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PlacementRequest<'a> {
    pub screen_x: Option<i32>,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub bridge: Option<&'a ShellBridgeLease>,
    pub bridge_setup: Duration,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Target {
    window: HWND,
    size: (i32, i32),
    origin: (i32, i32),
}

#[derive(Default)]
struct Settling {
    target: Option<Target>,
    stable: u8,
    pending: Option<Instant>,
}

#[derive(Debug, Eq, PartialEq)]
enum Action {
    Observe,
    Move,
    Done,
}

impl Settling {
    fn observe(&mut self, target: Target, actual: (i32, i32), now: Instant) -> Action {
        if self.target != Some(target) {
            *self = Self {
                target: Some(target),
                ..Self::default()
            };
        }
        if actual == target.origin {
            self.pending = None;
            self.stable = self.stable.saturating_add(1);
            if self.stable >= REQUIRED_STABLE_SAMPLES {
                return Action::Done;
            }
        } else {
            self.stable = 0;
            // SetWindowPos is asynchronous across shell threads. Give the previous
            // request time to land before asking Windows to move the same window.
            if self
                .pending
                .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(64))
            {
                return Action::Move;
            }
        }
        Action::Observe
    }
}

pub(super) fn place_flyout(
    request: PlacementRequest<'_>,
    mut find_window: impl FnMut() -> Option<HWND>,
    mut is_current: impl FnMut() -> bool,
    mut set_position: impl FnMut(HWND, i32, i32) -> bool,
    mut configure_bridge: impl FnMut(&ShellBridgeLease, i32, i32) -> bool,
) -> PlacementOutcome {
    let deadline = Instant::now() + WINDOW_SETTLE_TIMEOUT;
    let mut settling = Settling::default();
    let mut bridge_configuration = request.bridge_setup;
    let mut positioning = Duration::ZERO;
    let mut discovery_wait = Duration::ZERO;
    let mut bridge_configured = false;
    while Instant::now() < deadline {
        if !is_current() {
            return cancelled_outcome(discovery_wait, bridge_configuration, positioning);
        }
        let Some((window, rect)) = find_window()
            .and_then(|window| visible_window_rect(window).map(|rect| (window, rect)))
        else {
            settling = Settling::default();
            discovery_wait = discovery_wait.saturating_add(sleep_for_settle());
            continue;
        };
        let size = (
            rect.right.saturating_sub(rect.left),
            rect.bottom.saturating_sub(rect.top),
        );
        if size.0 <= 0 || size.1 <= 0 {
            settling = Settling::default();
            discovery_wait = discovery_wait.saturating_add(sleep_for_settle());
            continue;
        }
        if let Some(bridge) = request.bridge
            && !bridge_configured
        {
            if !is_current() {
                return cancelled_outcome(
                    discovery_wait,
                    bridge_configuration,
                    positioning,
                );
            }
            let configured = Instant::now();
            bridge_configured = configure_bridge(
                bridge,
                request.screen_x.unwrap_or(request.anchor_x),
                request.anchor_y,
            );
            bridge_configuration =
                bridge_configuration.saturating_add(configured.elapsed());
        }
        if !is_current() {
            return cancelled_outcome(discovery_wait, bridge_configuration, positioning);
        }
        let started = Instant::now();
        if let Some(origin) = target_origin(request, size) {
            match settling.observe(
                Target {
                    window,
                    size,
                    origin,
                },
                (rect.left, rect.top),
                started,
            ) {
                Action::Move => {
                    if set_position(window, origin.0, origin.1) {
                        settling.pending = Some(started);
                    }
                }
                Action::Done => {
                    return PlacementOutcome {
                        discovery_wait,
                        bridge_configuration,
                        positioning: positioning.saturating_add(started.elapsed()),
                        timed_out: false,
                        success: true,
                    };
                }
                Action::Observe => (),
            }
        } else {
            settling = Settling::default();
        }
        positioning = positioning.saturating_add(started.elapsed());
        discovery_wait = discovery_wait.saturating_add(sleep_for_settle());
    }
    PlacementOutcome {
        discovery_wait,
        bridge_configuration,
        positioning,
        timed_out: true,
        success: false,
    }
}

fn cancelled_outcome(
    discovery_wait: Duration,
    bridge_configuration: Duration,
    positioning: Duration,
) -> PlacementOutcome {
    PlacementOutcome {
        discovery_wait,
        bridge_configuration,
        positioning,
        timed_out: false,
        success: false,
    }
}

fn sleep_for_settle() -> Duration {
    let started = Instant::now();
    thread::sleep(WINDOW_SETTLE_RETRY);
    started.elapsed()
}

fn target_origin(request: PlacementRequest<'_>, size: (i32, i32)) -> Option<(i32, i32)> {
    let display = nearest_display_to_point(
        request.screen_x.unwrap_or(request.anchor_x),
        request.anchor_y,
    )
    .ok()?;
    let dpi = display.dpi().map_or(96, lotus_ui::geometry::DpiScale::dpi);
    let inset = EDGE_INSET_DIP.saturating_mul(i32::try_from(dpi).unwrap_or(96)) / 96;
    Some(fit_to_work_area(
        display.work_area,
        size,
        request.screen_x,
        request.anchor_y,
        inset,
    ))
}

fn fit_to_work_area(
    area: ScreenArea,
    (width, height): (i32, i32),
    screen_x: Option<i32>,
    anchor_y: i32,
    inset: i32,
) -> (i32, i32) {
    let margin = inset.min(area.width().saturating_sub(width).max(0) / 2);
    let right = area.right.saturating_sub(width).saturating_sub(margin);
    let left = area.left.saturating_add(margin);
    let x = screen_x
        .map_or(right, |x| x.saturating_sub(width / 2))
        .clamp(left, right.max(left));
    area.clamp_origin_for_size(x, anchor_y.saturating_sub(height), width, height)
}

pub(super) fn set_window_position(window: HWND, x: i32, y: i32) -> bool {
    unsafe {
        SetWindowPos(
            window,
            None,
            x,
            y,
            0,
            0,
            SET_WINDOW_POS_FLAGS(
                SWP_NOSIZE.0 | SWP_NOZORDER.0 | SWP_NOACTIVATE.0 | SWP_ASYNCWINDOWPOS.0,
            ),
        )
    }
    .is_ok()
}
