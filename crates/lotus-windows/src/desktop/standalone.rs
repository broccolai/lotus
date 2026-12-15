//! Show Desktop for a desktop without an Explorer COM server.
use std::collections::HashMap;

use lotus_core::window::TrackedWindowKey;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_STYLE, GetWindowLongW, IsIconic, IsWindowVisible, SW_MINIMIZE,
    SW_RESTORE, ShowWindowAsync, WS_MINIMIZEBOX,
};
use windows::core::BOOL;

use crate::window_tracker::with_live_tracked_window;

#[derive(Default)]
pub struct StandaloneDesktop {
    minimized: Vec<TrackedWindowKey>,
}

impl StandaloneDesktop {
    pub fn toggle(&mut self, windows: impl Iterator<Item = TrackedWindowKey>) {
        if !self.minimized.is_empty() {
            self.restore();
            return;
        }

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
                self.minimized.push(key);
            }
        }
    }

    fn restore(&mut self) {
        for key in self.minimized.drain(..).rev() {
            // A closed or recycled HWND must never inherit the prior window's restore.
            with_live_tracked_window(key, |hwnd| unsafe {
                if IsWindowVisible(hwnd).as_bool() && IsIconic(hwnd).as_bool() {
                    let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                }
            });
        }
    }
}

impl Drop for StandaloneDesktop {
    fn drop(&mut self) {
        self.restore();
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
