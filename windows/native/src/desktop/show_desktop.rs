//! Show Desktop and Minimize All without an Explorer COM server.
use std::collections::HashMap;

use lotus_core::window::TrackedWindowKey;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_STYLE, GetWindowLongW, IsIconic, IsWindowVisible, SW_MINIMIZE,
    SW_RESTORE, ShowWindowAsync, WS_MINIMIZEBOX,
};
use windows::core::BOOL;

use crate::applications::window_tracker::with_live_tracked_window;

#[derive(Default)]
pub struct ShowDesktop {
    desktop: Vec<TrackedWindowKey>,
    minimize_all: Vec<TrackedWindowKey>,
}

impl ShowDesktop {
    pub fn toggle(&mut self, windows: impl Iterator<Item = TrackedWindowKey>) {
        if self.desktop.is_empty() {
            Self::minimize(windows, &mut self.desktop, &mut self.minimize_all);
        } else {
            Self::restore(&mut self.desktop);
        }
    }

    pub fn minimize_all(&mut self, windows: impl Iterator<Item = TrackedWindowKey>) {
        // Repeating Win+M must not toggle the desktop or discard pending undo.
        Self::minimize(windows, &mut self.minimize_all, &mut self.desktop);
    }

    pub fn undo_minimize_all(&mut self) {
        Self::restore(&mut self.minimize_all);
    }

    fn minimize(
        windows: impl Iterator<Item = TrackedWindowKey>,
        journal: &mut Vec<TrackedWindowKey>,
        other: &mut Vec<TrackedWindowKey>,
    ) {
        // Application assignments are unordered. Snapshot the desktop stacking
        // order before any minimize requests can move windows in that order.
        let mut order = WindowOrder {
            candidates: windows.map(|key| (key.id.get(), key)).collect(),
            ordered: Vec::new(),
        };
        let state = LPARAM((&raw mut order).addr().cast_signed());
        // EnumWindows runs synchronously on this desktop, before any mutations.
        if unsafe { EnumWindows(Some(collect_window), state) }.is_err() {
            return;
        }

        // Win+M may be used for an entire session without an undo.
        journal.retain(|key| with_live_tracked_window(*key, |_| ()).is_some());
        for key in order.ordered {
            // Only journal accepted requests for live, visible, minimizable
            // application windows. Leave pre-minimized windows alone.
            let accepted = with_live_tracked_window(key, |hwnd| unsafe {
                IsWindowVisible(hwnd).as_bool()
                    && !IsIconic(hwnd).as_bool()
                    && GetWindowLongW(hwnd, GWL_STYLE).cast_unsigned() & WS_MINIMIZEBOX.0
                        != 0
                    && ShowWindowAsync(hwnd, SW_MINIMIZE).as_bool()
            });
            if accepted == Some(true) {
                // A manually reopened window now belongs to this action alone.
                other.retain(|old| *old != key);
                journal.retain(|old| *old != key);
                journal.push(key);
            }
        }
    }

    fn restore(journal: &mut Vec<TrackedWindowKey>) {
        for key in journal.drain(..).rev() {
            // A closed or recycled HWND must never inherit the prior window's restore.
            with_live_tracked_window(key, |hwnd| unsafe {
                if !IsWindowVisible(hwnd).as_bool() || !IsIconic(hwnd).as_bool() {
                    return;
                }
                // A window can move to another virtual desktop after minimization.
                let mut cloaked = 0_u32;
                if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4)
                    .is_ok()
                    && cloaked == 0
                {
                    let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                }
            });
        }
    }
}

impl Drop for ShowDesktop {
    fn drop(&mut self) {
        // Only Show Desktop is temporary. Ordinary minimization survives exit.
        Self::restore(&mut self.desktop);
    }
}

struct WindowOrder {
    candidates: HashMap<u64, TrackedWindowKey>,
    ordered: Vec<TrackedWindowKey>,
}

unsafe extern "system" fn collect_window(hwnd: HWND, state: LPARAM) -> BOOL {
    // The synchronous enumeration owns the only access to the stack-local snapshot.
    let order = unsafe {
        &mut *std::ptr::with_exposed_provenance_mut::<WindowOrder>(state.0.cast_unsigned())
    };
    if let Some(key) = order.candidates.get(&(hwnd.0.addr() as u64)) {
        order.ordered.push(*key);
    }
    BOOL(1)
}
