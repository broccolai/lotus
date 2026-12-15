use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindow, IsWindowVisible, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindowAsync,
};

use super::taskbar_windows::{TaskbarWindowIdentity, taskbar_windows};

/// Restores every taskbar window that this transaction actually hid.
pub(super) struct TaskbarVisibilityTransaction {
    hidden_windows: Vec<TaskbarWindowIdentity>,
}

impl TaskbarVisibilityTransaction {
    pub(super) const fn start() -> Self {
        Self {
            hidden_windows: Vec::new(),
        }
    }

    pub(super) fn hide_existing(&mut self) {
        self.hidden_windows
            .retain(|identity| identity.still_matches());
        for hwnd in taskbar_windows() {
            self.hide(hwnd);
        }
    }

    pub(super) fn hide(&mut self, hwnd: HWND) {
        // Location events are frequent even for an already hidden window.
        if !unsafe { IsWindowVisible(hwnd).as_bool() } {
            return;
        }
        let Some(identity) = TaskbarWindowIdentity::capture(hwnd) else {
            return;
        };
        if !identity.still_matches() {
            return;
        }
        // Record only accepted requests, including a reused HWND with a new owner.
        if unsafe { ShowWindowAsync(hwnd, SW_HIDE) }.as_bool()
            && !self.hidden_windows.contains(&identity)
        {
            self.hidden_windows.retain(|old| old.hwnd() != hwnd);
            self.hidden_windows.push(identity);
        }
    }

    fn restore(&self) {
        for identity in &self.hidden_windows {
            let hwnd = identity.hwnd();
            // SAFETY: The handle is only used when Windows still recognizes it.
            if identity.still_matches() && unsafe { IsWindow(Some(hwnd)).as_bool() } {
                // SAFETY: This restores only a taskbar window that was visible when
                // the guardian first observed it, without activating it.
                let _ = unsafe { ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE) };
            }
        }
    }
}

impl Drop for TaskbarVisibilityTransaction {
    fn drop(&mut self) {
        self.restore();
    }
}
