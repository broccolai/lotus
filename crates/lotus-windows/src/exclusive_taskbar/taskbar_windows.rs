use std::env;
use std::path::PathBuf;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, IsWindow, SW_SHOWNOACTIVATE, ShowWindowAsync,
};

pub(super) use crate::platform::windows::taskbar::{is_taskbar_window, taskbar_windows};
use crate::window_tracker::process_image_path;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct TaskbarWindowIdentity {
    hwnd: HWND,
    process_id: u32,
    thread_id: u32,
}

impl TaskbarWindowIdentity {
    pub(super) fn capture(hwnd: HWND) -> Option<Self> {
        if !is_taskbar_window(hwnd) {
            return None;
        }
        let mut process_id = 0;
        let thread_id =
            unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut process_id)) };
        (thread_id != 0 && trusted_explorer(process_id)).then_some(Self {
            hwnd,
            process_id,
            thread_id,
        })
    }

    pub(super) const fn process_id(self) -> u32 {
        self.process_id
    }

    pub(super) fn hwnd(self) -> HWND {
        self.hwnd
    }

    pub(super) fn still_matches(self) -> bool {
        if !unsafe { IsWindow(Some(self.hwnd)) }.as_bool() || !is_taskbar_window(self.hwnd)
        {
            return false;
        }
        let mut process_id = 0;
        let thread_id =
            unsafe { GetWindowThreadProcessId(self.hwnd, Some(&raw mut process_id)) };
        thread_id == self.thread_id
            && process_id == self.process_id
            && trusted_explorer(process_id)
    }
}

pub(crate) fn is_explorer_window(hwnd: HWND) -> bool {
    let mut pid = 0;
    let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    thread != 0 && trusted_explorer(pid)
}

fn trusted_explorer(process_id: u32) -> bool {
    let Some(actual) = process_image_path(process_id) else {
        return false;
    };
    let Some(system_root) = env::var_os("SystemRoot") else {
        return false;
    };
    actual.as_os_str().to_string_lossy().eq_ignore_ascii_case(
        PathBuf::from(system_root)
            .join("explorer.exe")
            .as_os_str()
            .to_string_lossy()
            .as_ref(),
    )
}

pub(super) fn restore_verified_taskbars() {
    for hwnd in taskbar_windows() {
        if TaskbarWindowIdentity::capture(hwnd).is_some() {
            let _ = unsafe { ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE) };
        }
    }
}
