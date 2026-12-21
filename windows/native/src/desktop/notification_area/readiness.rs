//! The shell announces each new tray on its desktop. Only a supervised
//! sign-in owns the session-wide event. Neither operation waits for clients.
use std::cell::{Cell, OnceCell};
use std::os::windows::io::{FromRawHandle, OwnedHandle};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::StationsAndDesktops::{EnumDesktopWindows, GetThreadDesktop};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcessId, GetCurrentThreadId, SetEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, PostMessageW, RegisterWindowMessageW, SetPropW,
};
use windows::core::w;

use crate::desktop::host::Supervisor;

#[derive(Default)]
pub(super) struct Registration {
    retried: Cell<bool>,
    announced: Cell<bool>,
    published: OnceCell<Published>,
}

struct Published {
    button_created: u32,
    _signal: Option<OwnedHandle>,
}

impl Registration {
    // Only the dock calls this after laying out real buttons. No public
    // window message can trigger a broadcast or signal on behalf of the dock.
    pub(super) fn synchronize(&self, tray: HWND, changed: bool) -> Option<u32> {
        if let Some(ready) = self.published.get() {
            return changed.then_some(ready.button_created);
        }

        // This HWND owns the property until WM_NCDESTROY. Clients look it up
        // as soon as they learn that a replacement taskbar is present.
        let button_created = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
        let published = button_created != 0
            && unsafe { SetPropW(tray, w!("TaskbandHWND"), Some(HANDLE(tray.0))) }.is_ok();
        // Give transient registration failures one coalesced retry before
        // announcing. A persistent taskband failure must not strand tray icons.
        if !published && !self.retried.replace(true) {
            crate::applications::window_tracker::request_button_sync();
            return None;
        }
        if !self.announced.replace(true) {
            broadcast();
        }
        if !published {
            return None;
        }
        self.published.get_or_init(|| Published {
            button_created,
            _signal: signal(),
        });
        Some(button_created)
    }
}

fn signal() -> Option<OwnedHandle> {
    if !Supervisor::inherited()?.active_sign_in() {
        return None;
    }

    // Like Explorer, create a signalled manual-reset event and signal it
    // explicitly for waiters that created the object before the shell.
    // SAFETY: No inherited handle. The dock owns exactly one reference
    // until teardown and must never reset another process's event.
    let result = unsafe {
        CreateEventW(None, true, true, w!("Local\\TaskbarCreated")).and_then(|event| {
            let owner = OwnedHandle::from_raw_handle(event.0);
            SetEvent(event)?;
            Ok(owner)
        })
    };
    result
        .inspect_err(|error| {
            crate::diagnostics::record_error("desktop.taskbar_ready", error);
        })
        .ok()
}

// Re-register running apps after a dock restart. Stay on this desktop.
fn broadcast() {
    unsafe extern "system" fn notify(hwnd: HWND, message: LPARAM) -> windows::core::BOOL {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut process)) };
        if process != unsafe { GetCurrentProcessId() } {
            let _ = unsafe {
                PostMessageW(
                    Some(hwnd),
                    u32::try_from(message.0).unwrap_or_default(),
                    WPARAM(0),
                    LPARAM(0),
                )
            };
        }
        windows::core::BOOL(1)
    }
    let message = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    if message != 0
        && let Ok(desktop) = unsafe { GetThreadDesktop(GetCurrentThreadId()) }
    {
        let _ = unsafe {
            EnumDesktopWindows(
                Some(desktop),
                Some(notify),
                LPARAM((message as usize).cast_signed()),
            )
        };
    }
}
