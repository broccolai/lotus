//! The supervisor selects a single Snap owner before the desktop starts.
//! No hooks, timers or shortcuts are installed by this module in Windows mode.
mod assist;
mod board;
mod drag;
mod hover;
mod picker;
mod preview;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use board::{Boards, Frame, Monitor, Plan, Spacing, Target};
use drag::{Drag, DropAction, Listener};
use lotus_core::settings::DockSettings;
use lotus_core::tiling::Zone;
use lotus_core::window::WindowInfo;
use picker::{LayoutPicker, PickerEvent};
use preview::Palette;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, KillTimer, PostThreadMessageW, SHOW_WINDOW_CMD, SW_MINIMIZE,
    SW_RESTORE, SetTimer, ShowWindowAsync, WM_TIMER,
};

use super::window_tracker::{WindowTracker, with_live_tracked_window};
use crate::desktop::host;
use crate::window::interaction::{NativeMessage, activate_exact_window};
use crate::window::messages::TILE_SHORTCUT;

static READY: AtomicBool = AtomicBool::new(false);

pub(crate) fn cancel_drag() {
    drag::ESCAPES.fetch_add(1, Ordering::Relaxed);
}

// Check before claiming the chord. Keep DWM, tracker locks and window
// operations on the UI thread, where Frame rechecks the target at dispatch.
pub(crate) fn accepts_shortcut(hwnd: HWND) -> bool {
    !hwnd.is_invalid()
        && super::placement::has_resizable_style(hwnd)
        && board::windowed_display(hwnd).is_some()
}

pub(crate) fn post_key(thread: u32, key: u16, alt: bool) -> bool {
    if !READY.load(Ordering::Acquire) || !matches!(key, 0x25..=0x28) {
        return false;
    }
    let command = usize::from(key) | (usize::from(alt) << 8);
    // Capture the target before queuing. A delayed shortcut cannot act on a new foreground app.
    unsafe {
        let target = GetForegroundWindow();
        accepts_shortcut(target)
            && PostThreadMessageW(
                thread,
                TILE_SHORTCUT,
                WPARAM(command),
                LPARAM(target.0.addr().cast_signed()),
            )
            .is_ok()
    }
}

pub struct TilingContext<'a> {
    pub settings: &'a DockSettings,
    pub theme: &'a lotus_ui::theme::Theme,
    pub graphics: &'a crate::graphics::DeviceState,
}

pub struct Tiling {
    _listener: Listener,
    boards: Boards,
    drag: Option<Drag>,
    picker: Option<LayoutPicker>,
    hover: hover::Hover,
    offer: Option<assist::Offer>,
    pending: Option<Pending>,
    timer: Option<usize>,
    gaps: Spacing,
    revision: u64,
    topology: u64,
}

struct Pending {
    source: Frame,
    target: Target,
    keyboard: bool,
    plan: Plan,
    started: Instant,
}

impl Tiling {
    pub fn start() -> Option<Self> {
        if !host::replaces_snap()
            || !host::Supervisor::inherited().is_some_and(|p| p.active_sign_in())
        {
            return None;
        }
        let listener = Listener::start().or_else(|| {
            crate::diagnostics::record_message(
                "tiling.events",
                "Move/size events unavailable",
            );
            None
        })?;
        Some(Self {
            _listener: listener,
            boards: Boards::default(),
            drag: None,
            picker: None,
            hover: hover::Hover::default(),
            offer: None,
            pending: None,
            timer: None,
            gaps: Spacing::default(),
            revision: 0,
            topology: 0,
        })
    }

    pub fn suspend(&mut self) {
        READY.store(false, Ordering::Release);
        Listener::take();
        self.drag = None;
        self.pending = None;
        self.picker = None;
        self.hover.reset();
        self.offer = None;
        self.boards = Boards::default();
        self.stop_timer();
    }

    pub fn handle(
        &mut self,
        message: &NativeMessage,
        tracker: &WindowTracker,
        context: &TilingContext<'_>,
        topology: u64,
        heartbeat: bool,
    ) {
        let settings = context.settings;
        READY.store(true, Ordering::Release);
        let gaps = Spacing::new(settings);
        let refresh = self.gaps != gaps || self.topology != topology;
        if refresh {
            self.topology = topology;
            self.gaps = gaps;
            self.drag = None;
            self.pending = None;
            self.dismiss_picker(PickerEvent::Dismiss);
            self.hover.reset();
            self.offer = None;
        }
        if refresh || self.revision != tracker.window_revision() {
            self.revision = tracker.window_revision();
            self.boards
                .reconcile(gaps, tracker.current_windows(), refresh);
        }
        if let Some((hwnd, start)) = Listener::take() {
            self.offer = None;
            self.boundary(hwnd, start, tracker, settings);
        }
        if message.is_thread_message() && message.id() == TILE_SHORTCUT {
            self.offer = None;
            self.shortcut(message, tracker, settings);
        } else if let Some(selection) = self
            .picker
            .as_mut()
            .and_then(|p| p.input(message, &self.boards, self.gaps))
        {
            self.dismiss_picker(selection);
        }
        if let Some(offer) = &mut self.offer {
            match offer.input(
                message,
                heartbeat,
                &self.boards,
                tracker.current_windows(),
                context,
            ) {
                assist::Outcome::Wait => (),
                assist::Outcome::Dismiss => {
                    if let Some(key) = offer.return_target() {
                        let _ = with_live_tracked_window(key, activate_exact_window);
                    }
                    self.offer = None;
                }
                assist::Outcome::Select(selection) => {
                    let (frame, target, plan) = *selection;
                    let _ = with_live_tracked_window(frame.key, activate_exact_window);
                    self.offer = None;
                    self.defer(frame, target, plan, false);
                }
            }
        }
        if message.id() == WM_TIMER
            && message.is_thread_message()
            && self.timer == Some(message.parameter())
        {
            self.tick();
        }
        if heartbeat && self.offer.is_none() {
            self.sample_hover(tracker, settings);
        }
        if self.drag.is_none() && self.pending.is_none() {
            self.stop_timer();
        } else if self.timer.is_none() {
            let timer = unsafe { SetTimer(None, 0, 16, None) };
            if timer == 0 {
                self.drag = None;
                self.pending = None;
            } else {
                self.timer = Some(timer);
            }
        }
    }

    fn stop_timer(&mut self) {
        if let Some(id) = self.timer.take() {
            let _ = unsafe { KillTimer(None, id) };
        }
    }

    fn tick(&mut self) {
        if let Some(drag) = &mut self.drag
            && !drag.tick(&self.boards, self.gaps)
        {
            self.drag = None;
        }
        if let Some(pending) = self.pending.take()
            && pending.started.elapsed() < Duration::from_millis(400)
            && let Some(now) = Frame::read(pending.source.key)
            && now.display == pending.source.display
        {
            if !now.zoomed && now.foreground() {
                // Focus handoff or an asynchronous restore may outlive a
                // sibling. Commit only the layout the user actually chose.
                if (pending.source.zoomed || pending.source == now)
                    && let Some(monitor) = Monitor::new(now.display, self.gaps)
                    && self.boards.plan(now, monitor, pending.target).as_ref()
                        == Some(&pending.plan)
                {
                    self.place(now, pending.plan, now, pending.keyboard);
                }
            } else if now.foreground()
                || pending.started.elapsed() < Duration::from_millis(75)
            {
                self.pending = Some(pending);
            }
        }
    }

    fn boundary(
        &mut self,
        hwnd: HWND,
        start: bool,
        tracker: &WindowTracker,
        settings: &DockSettings,
    ) {
        let previous = self.drag.take();
        let Some(now) = tracked(tracker, hwnd) else {
            return;
        };
        if start {
            self.pending = None;
            self.picker = None;
            self.drag = Drag::start(now, Palette::read(settings));
        } else if let Some(mut drag) = previous {
            let before = drag.before;
            let Some(action) = drag.finish(&mut self.boards, self.gaps, now) else {
                return;
            };
            match action {
                DropAction::Tile(plan) => self.place(now, plan, before, false),
                DropAction::Fill(monitor) => self.boards.fill(now, before, monitor),
            }
        }
    }

    fn shortcut(
        &mut self,
        message: &NativeMessage,
        tracker: &WindowTracker,
        settings: &DockSettings,
    ) {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.addr() != message.data().cast_unsigned() || self.drag.is_some() {
            return;
        }
        // A passive hover must not consume the next keyboard shortcut.
        self.dismiss_picker(PickerEvent::Dismiss);
        let Some(frame) = tracked(tracker, hwnd) else {
            return;
        };
        self.pending = None;
        match message.parameter() {
            0x25 | 0x125 => self.snap(frame, Zone::Left),
            0x27 | 0x127 => self.snap(frame, Zone::Right),
            0x126 => self.snap(frame, Zone::Top),
            0x128 => self.snap(frame, Zone::Bottom),
            0x26 if !frame.zoomed => {
                if let Some(monitor) = Monitor::new(frame.display, self.gaps) {
                    self.boards.fill(frame, frame, monitor);
                }
            }
            0x28 if frame.zoomed => self.show(frame, SW_RESTORE),
            0x28 if !self.boards.float(frame) => self.show(frame, SW_MINIMIZE),
            0x5a => {
                self.picker = LayoutPicker::open(
                    frame,
                    Palette::read(settings),
                    &self.boards,
                    self.gaps,
                    None,
                );
            }
            _ => (),
        }
    }

    fn place(&mut self, frame: Frame, plan: Plan, before: Frame, keyboard: bool) {
        let expected = plan.area;
        self.offer = self
            .boards
            .place(frame, plan, before)
            .map(|slot| assist::Offer::new(frame.key, expected, slot, keyboard));
    }

    fn defer(&mut self, source: Frame, target: Target, plan: Plan, keyboard: bool) {
        if !source.zoomed || show_window(source, SW_RESTORE) {
            self.pending = Some(Pending {
                source,
                target,
                keyboard,
                plan,
                started: Instant::now(),
            });
        }
    }

    fn snap(&mut self, frame: Frame, zone: Zone) {
        if let Some(monitor) = Monitor::new(frame.display, self.gaps)
            && let Some(plan) = self.boards.plan(frame, monitor, Target::Fixed(zone))
        {
            if frame.zoomed {
                self.defer(frame, Target::Fixed(zone), plan, true);
            } else {
                self.place(frame, plan, frame, true);
            }
        }
    }

    fn show(&mut self, frame: Frame, cmd: SHOW_WINDOW_CMD) {
        if show_window(frame, cmd) {
            self.boards.detach(frame.key);
        }
    }
}

impl Drop for Tiling {
    fn drop(&mut self) {
        self.suspend();
    }
}

fn show_window(frame: Frame, command: SHOW_WINDOW_CMD) -> bool {
    with_live_tracked_window(frame.key, |hwnd| {
        Frame::from_hwnd(frame.key, hwnd) == Some(frame)
            && unsafe { ShowWindowAsync(hwnd, command).as_bool() }
    }) == Some(true)
}

fn tracked(tracker: &WindowTracker, hwnd: HWND) -> Option<Frame> {
    let key = tracker
        .current_windows()
        .iter()
        .find(|w| !w.taskbar_suppressed && w.id.get() == hwnd.0.addr() as u64)
        .map(WindowInfo::key)?;
    Frame::read(key)
}
