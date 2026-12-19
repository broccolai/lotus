//! `TaskbarList` messages received on our own `Shell_TrayWnd`. `ExplorerFrame`
//! resolves `TaskbandHWND` before posting progress or sending a borrowed icon.
use std::collections::HashMap;

use lotus_core::window::TrackedWindowKey;
use lotus_dock::activity::{Activity, Progress, State};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, HICON, InSendMessage, PostMessageW, RegisterWindowMessageW,
    SetPropW, WM_NULL, WM_USER,
};
use windows::core::w;

use crate::native_icon::raster::rasterize_icon;
use crate::window_tracker::with_live_tracked_window;

const VALUE: u32 = WM_USER + 64;
const STATE: u32 = WM_USER + 65;
const OVERLAY: u32 = WM_USER + 79;

#[derive(Default)]
pub(super) struct Buttons {
    ready: u32,
    windows: HashMap<TrackedWindowKey, Activity>,
    sequence: u64,
    dirty: bool,
    hide_badges: bool,
    quiet: bool,
}

impl Buttons {
    pub(super) fn sync(
        &mut self,
        tray: HWND,
        keys: impl Iterator<Item = TrackedWindowKey>,
    ) {
        if self.ready == 0 {
            // The tray owns this property until WM_NCDESTROY. Never publish
            // a button until callers can resolve the receiving HWND.
            let ready = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
            if ready == 0
                || unsafe { SetPropW(tray, w!("TaskbandHWND"), Some(HANDLE(tray.0))) }
                    .is_err()
            {
                return;
            }
            self.ready = ready;
            self.preferences(tray);
        }

        let mut old = std::mem::take(&mut self.windows);
        for key in keys {
            if self.windows.contains_key(&key) {
                continue;
            }
            if let Some(activity) = old.remove(&key) {
                self.windows.insert(key, activity);
            } else if with_live_tracked_window(key, |window| {
                // Never block the dock on an application's message pump.
                unsafe { PostMessageW(Some(window), self.ready, WPARAM(0), LPARAM(0)) }
                    .is_ok()
            }) == Some(true)
            {
                self.windows.insert(key, Activity::EMPTY);
            }
        }
        if old.values().any(|item| *item != Activity::EMPTY) {
            self.changed(tray);
        }
    }

    pub(super) fn preferences(&mut self, tray: HWND) {
        let advanced = windows_registry::CURRENT_USER
            .open(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced")
            .ok();
        let disabled = |name: &str| {
            advanced.as_ref().and_then(|key| key.get_u32(name).ok()) == Some(0)
        };
        let next = (disabled("TaskbarBadges"), disabled("TaskbarFlashing"));
        if (self.hide_badges, self.quiet) != next {
            (self.hide_badges, self.quiet) = next;
            self.changed(tray);
        }
    }

    pub(super) fn take_changes(&mut self) -> Option<HashMap<TrackedWindowKey, Activity>> {
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        Some(
            self.windows
                .iter()
                .filter(|(_, item)| **item != Activity::EMPTY)
                .map(|(key, item)| {
                    let mut visible = item.clone();
                    if self.hide_badges {
                        visible.overlay = None;
                    }
                    visible.attention &= !self.quiet;
                    (*key, visible)
                })
                .collect(),
        )
    }

    fn changed(&mut self, tray: HWND) {
        if !std::mem::replace(&mut self.dirty, true) {
            // A synchronous overlay may arrive while GetMessage is waiting.
            let _ = unsafe { PostMessageW(Some(tray), WM_NULL, WPARAM(0), LPARAM(0)) };
        }
    }

    pub(super) fn receive(&mut self, tray: HWND, message: u32, w: WPARAM, l: LPARAM) {
        let attention = super::minimize::Targets::attention(message, w);
        let address = match message {
            VALUE | STATE | OVERLAY => w.0,
            _ if attention.is_some() => l.0.cast_unsigned(),
            _ => return,
        };
        // USER handles can be sign-extended by a 32-bit sender.
        let Ok(id) = u32::try_from(address)
            .or_else(|_| i32::try_from(address.cast_signed()).map(i32::cast_unsigned))
        else {
            return;
        };
        let Some((&key, current)) = self
            .windows
            .iter_mut()
            .find(|(key, _)| key.id.get() == u64::from(id))
        else {
            return;
        };
        let Some(hwnd) = with_live_tracked_window(key, |hwnd| hwnd) else {
            return;
        };
        let mut next = current.clone();
        match message {
            VALUE => {
                // ExplorerFrame maps the fraction to 1..=0xfffd and uses
                // 0xfffe for complete. Zero is also sent for an empty range.
                let Ok(value @ 0..=0xfffe) = u16::try_from(l.0) else {
                    return;
                };
                let state = match current.progress.map(|progress| progress.state) {
                    Some(state @ (State::Error | State::Paused)) => state,
                    _ => State::Normal,
                };
                next.progress = Some(Progress {
                    state,
                    fraction: if value == 0xfffe {
                        u16::MAX
                    } else {
                        value.saturating_sub(1)
                    },
                });
            }
            STATE => {
                let state = match l.0 {
                    0 => None,
                    1 => Some(State::Indeterminate),
                    2 => Some(State::Normal),
                    4 => Some(State::Error),
                    8 => Some(State::Paused),
                    _ => return,
                };
                next.progress = state.map(|state| Progress {
                    state,
                    fraction: current.progress.map_or(0, |progress| progress.fraction),
                });
            }
            OVERLAY if l.0 == 0 => next.overlay = None,
            OVERLAY => {
                // The sender destroys its temporary CopyIcon after the
                // synchronous call. Only owned pixels can leave this handler.
                if !unsafe { InSendMessage() }.as_bool() {
                    return;
                }
                let handle =
                    HICON(std::ptr::with_exposed_provenance_mut(l.0.cast_unsigned()));
                let Ok(icon) = rasterize_icon(handle, "taskbar", 32) else {
                    return;
                };
                self.sequence = self.sequence.wrapping_add(1);
                next.overlay = Some((self.sequence, icon));
            }
            _ => {
                next.attention =
                    attention == Some(true) && unsafe { GetForegroundWindow() } != hwnd;
            }
        }
        if next != *current {
            *current = next;
            self.changed(tray);
        }
    }
}
