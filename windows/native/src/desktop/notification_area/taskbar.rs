//! `TaskbarList` messages received on our own `Shell_TrayWnd`. `ExplorerFrame`
//! resolves `TaskbandHWND` before posting progress or sending a borrowed icon.
use std::collections::HashMap;

use lotus_core::window::{TrackedWindowKey, WindowId, WindowInfo};
use lotus_dock::activity::{Activity, Progress, State};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    HICON, InSendMessage, PostMessageW, WM_NULL, WM_USER,
};

use crate::applications::window_tracker::{
    request_button_sync, request_refresh, taskbar_suppressed, with_live_tracked_window,
};
use crate::assets::native_icon::raster::rasterize_icon;

const VALUE: u32 = WM_USER + 64;
const STATE: u32 = WM_USER + 65;
const OVERLAY: u32 = WM_USER + 79;

// Playback position should not replace the normal running mark. Keep the
// native overlay and attention channels independent of progress.
fn shows_task_progress(executable: &std::path::Path) -> bool {
    !executable
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("Spotify.exe"))
}

// USER handles can be sign-extended by a 32-bit sender.
fn window_address(address: usize) -> Option<u64> {
    u32::try_from(address)
        .or_else(|_| i32::try_from(address.cast_signed()).map(i32::cast_unsigned))
        .ok()
        .map(u64::from)
}

// Shell create/destroy codes also carry AddTab/DeleteTab. Never retire an HWND
// here. Only a verified marker on a current button requires a presentation pass.
pub(super) fn membership(
    receiver: Option<&super::Receiver>,
    tray: HWND,
    w: WPARAM,
    l: LPARAM,
) {
    if w.0 == 2
        && let Some(mut tasks) =
            receiver.and_then(|state| state.tasks.try_borrow_mut().ok())
        && tasks.observe_delete(tray, l)
    {
        request_button_sync();
    } else {
        request_refresh();
    }
}

struct Button {
    announced: bool,
    activity: Activity,
    show_progress: bool,
}

#[derive(Default)]
pub(super) struct Buttons {
    windows: HashMap<TrackedWindowKey, Button>,
    sequence: u64,
    needs_sync: bool,
    dirty: bool,
    hide_badges: bool,
    quiet: bool,
}

impl Buttons {
    pub(super) const fn needs_sync(&self) -> bool {
        self.needs_sync
    }

    // DeleteTab sends synchronously while the marker is set. Capture only an
    // existing button's verified removal, even if AddTab beats enumeration.
    fn observe_delete(&mut self, tray: HWND, target: LPARAM) -> bool {
        let Some(id) = window_address(target.0.cast_unsigned()) else {
            return false;
        };
        let Some(&key) = self.windows.keys().find(|key| key.id.get() == id) else {
            return false;
        };
        if with_live_tracked_window(key, taskbar_suppressed) != Some(true) {
            return false;
        }
        if self
            .windows
            .remove(&key)
            .is_some_and(|button| button.activity != Activity::EMPTY)
        {
            self.changed(tray);
        }
        self.needs_sync = true;
        true
    }

    pub(super) fn sync<'a>(
        &mut self,
        tray: HWND,
        button_created: u32,
        windows: impl Iterator<Item = &'a WindowInfo>,
    ) {
        self.needs_sync = false;
        let mut old = std::mem::take(&mut self.windows);
        for window in windows {
            let key = window.key();
            if self.windows.contains_key(&key) {
                continue;
            }
            let previous = old.remove(&key);
            let first_attempt = previous.is_none();
            let mut button = previous.unwrap_or(Button {
                announced: false,
                activity: Activity::EMPTY,
                show_progress: true,
            });
            button.show_progress = shows_task_progress(&window.executable_path);
            if !button.show_progress && button.activity.progress.take().is_some() {
                self.changed(tray);
            }
            let admitted = with_live_tracked_window(key, |hwnd| {
                if taskbar_suppressed(hwnd) {
                    // The marker overtook projection. Reconcile even if it clears
                    // again before the worker publishes the suppressed snapshot.
                    self.needs_sync = true;
                    return false;
                }
                if !button.announced {
                    button.announced = unsafe {
                        PostMessageW(Some(hwnd), button_created, WPARAM(0), LPARAM(0))
                    }
                    .is_ok();
                }
                true
            });
            if admitted == Some(true) {
                // Retry a failed post once without waiting for layout changes.
                // Persistent failures (e.g. UIPI) must not drive a refresh loop.
                self.needs_sync |= !button.announced && first_attempt;
                self.windows.insert(key, button);
            } else if button.activity != Activity::EMPTY {
                self.changed(tray);
            }
        }
        if self.needs_sync {
            request_button_sync();
        }
        if old.values().any(|item| item.activity != Activity::EMPTY) {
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
                .filter(|(_, item)| item.activity != Activity::EMPTY)
                .map(|(key, item)| {
                    let mut visible = item.activity.clone();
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
        let Some(id) = window_address(address) else {
            return;
        };
        let id = if attention.is_some() {
            crate::applications::window_tracker::task_window_id(WindowId::new(id)).get()
        } else {
            id
        };
        let Some((&key, button)) =
            self.windows.iter_mut().find(|(key, _)| key.id.get() == id)
        else {
            return;
        };
        if !button.show_progress && matches!(message, VALUE | STATE) {
            return;
        }
        let current = &mut button.activity;
        let Some(_) = with_live_tracked_window(key, |hwnd| {
            (!taskbar_suppressed(hwnd)).then_some(hwnd)
        })
        .flatten() else {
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
                next.attention = attention == Some(true)
                    && crate::applications::activation::foreground_task() != Some(key.id);
            }
        }
        // Icon conversion can outlive the original window or button.
        if next != *current
            && with_live_tracked_window(key, taskbar_suppressed) == Some(false)
        {
            *current = next;
            self.changed(tray);
        }
    }
}
