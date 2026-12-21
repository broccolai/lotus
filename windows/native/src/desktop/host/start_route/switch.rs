//! Keep Windows' original Alt+Tab registration. The desktop receives the
//! first chord while the dock retains selection, cycling and cancellation.
use std::sync::atomic::{AtomicU64, Ordering};

use lotus_core::input::InputConfig;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowExW, GWLP_WNDPROC, GetPropW, GetShellWindow,
    GetWindowLongPtrW, HWND_MESSAGE, PostThreadMessageW, RemovePropW, SetPropW, WM_HOTKEY,
    WM_NCDESTROY,
};
use windows::core::{PCWSTR, w};

use super::{note, owner};
use crate::window::messages::INPUT_WAKE;

const RECEIVER: PCWSTR = w!("Lotus.SwitchRoute.v1");
const REQUEST: PCWSTR = w!("Lotus.SwitchRequest.v1");
const MAX_AGE: u64 = 150;

pub(super) fn locate() -> Option<HWND> {
    // SAFETY: Read only the procedure of our own windows on the pinned build.
    unsafe {
        let proc = GetModuleHandleW(w!("twinui.dll")).ok()?.0.addr() + 0xf9b0;
        for parent in [None, Some(HWND_MESSAGE)] {
            let mut previous = None;
            for _ in 0..512 {
                let Ok(window) =
                    FindWindowExW(parent, previous, PCWSTR::null(), PCWSTR::null())
                else {
                    break;
                };
                if owner(window).0 == std::process::id()
                    && GetWindowLongPtrW(window, GWLP_WNDPROC).cast_unsigned() == proc
                {
                    return Some(window);
                }
                previous = Some(window);
            }
        }
    }
    None
}

pub(super) fn attach(window: HWND) {
    // SAFETY: Recheck on the window's thread before subclassing.
    unsafe {
        let shell = GetShellWindow();
        if owner(window) != (std::process::id(), GetCurrentThreadId())
            || owner(shell).0 != std::process::id()
            || locate() != Some(window)
        {
            return note("switch receiver mismatch");
        }
        if SetWindowSubclass(window, Some(handle), 2, shell.0.addr()).as_bool()
            && SetPropW(shell, RECEIVER, Some(HANDLE(window.0))).is_ok()
        {
            note("switch receiver ready");
        } else {
            note("switch receiver unavailable");
        }
    }
}

/// A borrowed window identity. The input worker never waits for the desktop.
/// A lost acknowledgement expires so the UI cannot stay stuck in a drain.
pub(crate) struct SwitchHandoff {
    dock: Option<usize>,
    requested: AtomicU64,
}

impl SwitchHandoff {
    pub(crate) fn new(config: InputConfig) -> Self {
        let active = config.custom_alt_tab
            && super::super::Supervisor::inherited().is_some_and(|s| s.active_sign_in());
        Self {
            requested: AtomicU64::new(0),
            dock: if active {
                super::super::dock(std::process::id()).map(|dock| dock.0.addr())
            } else {
                None
            },
        }
    }

    fn dock(&self) -> Option<HWND> {
        self.dock
            .map(|address| HWND(std::ptr::with_exposed_provenance_mut(address)))
    }

    pub(crate) fn request(&self, sequence: u64) -> bool {
        let Some(dock) = self.dock() else {
            return false;
        };
        // SAFETY: Publish a scalar timestamp only on the input worker's dock.
        unsafe {
            let shell = GetShellWindow();
            let receiver = HWND(GetPropW(shell, RECEIVER).0);
            if receiver.is_invalid()
                || owner(receiver).0 != owner(shell).0
                || owner(dock).0 != std::process::id()
            {
                return false;
            }
            let Ok(tick) = usize::try_from(GetTickCount64()) else {
                return false;
            };
            let published = SetPropW(
                dock,
                REQUEST,
                Some(HANDLE(std::ptr::without_provenance_mut(tick))),
            )
            .is_ok();
            if published {
                self.requested.store(sequence, Ordering::Release);
            }
            published
        }
    }

    // Only a successful desktop grant removes the request. If it expired,
    // Windows owns this chord and Lotus must not open a second switcher.
    pub(crate) fn missed(&self, sequence: u64) -> bool {
        if self.requested.load(Ordering::Acquire) != sequence {
            return false;
        }
        self.dock().is_some_and(|dock| {
            // SAFETY: Presence only. Do not consume a later request.
            unsafe { !GetPropW(dock, REQUEST).is_invalid() }
        })
    }

    pub(crate) fn waiting(&self) -> bool {
        self.dock().is_some_and(pending)
    }

    pub(crate) fn clear(&self) {
        let Some(dock) = self.dock() else {
            return;
        };
        // SAFETY: Retire only the transient request on our own dock.
        if owner(dock).0 == std::process::id() {
            let _ = unsafe { RemovePropW(dock, REQUEST) };
        }
    }
}

fn pending(dock: HWND) -> bool {
    // SAFETY: The timestamp is never dereferenced.
    unsafe {
        let tick = GetPropW(dock, REQUEST).0.addr() as u64;
        tick != 0 && GetTickCount64().wrapping_sub(tick) < MAX_AGE
    }
}

fn grant() -> bool {
    let Some(host) = super::super::host() else {
        return false;
    };
    // SAFETY: Grant only the responsive dock verified by the supervisor.
    unsafe {
        let Ok(pid) = u32::try_from(GetPropW(host, super::super::RESPONSIVE_DOCK).0.addr())
        else {
            return false;
        };
        let Some(dock) = super::super::dock(pid) else {
            return false;
        };
        let (current, thread) = owner(dock);
        if matches!(pid, 0 | u32::MAX)
            || current != pid
            || thread == 0
            || GetPropW(dock, super::super::READY).is_invalid()
            || !pending(dock)
        {
            return false;
        }
        if AllowSetForegroundWindow(pid).is_err() {
            note("switch grant declined");
            return false;
        }
        if RemovePropW(dock, REQUEST).is_err() {
            return false;
        }
        // The dock heartbeat also drains the mailbox if this wake cannot be posted.
        let _ = PostThreadMessageW(thread, INPUT_WAKE, WPARAM(0), LPARAM(0));
        true
    }
}

unsafe extern "system" fn handle(
    window: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    // SAFETY: The subclass owns this mark until the receiver is destroyed.
    unsafe {
        if msg == WM_NCDESTROY {
            let shell = HWND(std::ptr::with_exposed_provenance_mut(data));
            if GetPropW(shell, RECEIVER).0 == window.0 {
                let _ = RemovePropW(shell, RECEIVER);
            }
            let _ = RemoveWindowSubclass(window, Some(handle), id);
        } else if msg == WM_HOTKEY
            && matches!(w.0, 0x28 | 0x29)
            && l.0 >> 16 == 9
            && GetShellWindow().0.addr() == data
            && owner(GetShellWindow()).0 == std::process::id()
            && grant()
        {
            return LRESULT(0);
        }
        DefSubclassProc(window, msg, w, l)
    }
}
