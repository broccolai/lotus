use std::sync::OnceLock;

use lotus_core::window::TrackedWindowKey;
use lotus_dock::scene::PixelRect;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::GetCurrentThreadStackLimits;
use windows::Win32::UI::WindowsAndMessaging::{
    ARW_HIDE, DeregisterShellHookWindow, GetWindowRect, GetWindowThreadProcessId,
    HSHELL_APPCOMMAND, HSHELL_GETMINRECT, InSendMessage, MINIMIZEDMETRICS,
    RegisterShellHookWindow, RegisterWindowMessageW, SPI_GETMINIMIZEDMETRICS,
    SPI_SETMINIMIZEDMETRICS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, s, w};

use crate::WindowHandle;
use crate::desktop::host::Supervisor;

type GetTaskman = unsafe extern "system" fn() -> HWND;
type SetTaskman = unsafe extern "system" fn(HWND) -> BOOL;

static MESSAGE: OnceLock<u32> = OnceLock::new();

pub(super) struct Lease {
    window: HWND,
    get: GetTaskman,
    set: SetTaskman,
    changed: bool,
}

impl Lease {
    pub(super) fn acquire(window: HWND) -> Option<Self> {
        if MESSAGE.get().is_none() {
            let message = unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) };
            if message == 0 {
                return None;
            }
            let _ = MESSAGE.set(message);
        }
        if !Supervisor::inherited()?.active_sign_in() {
            return None;
        }
        // These optional user32 exports associate the shell hook with the
        // task list. Never displace a previous owner, even on a startup race.
        unsafe {
            let lib = GetModuleHandleW(w!("user32.dll")).ok()?;
            let get: GetTaskman =
                std::mem::transmute(GetProcAddress(lib, s!("GetTaskmanWindow"))?);
            let set: SetTaskman =
                std::mem::transmute(GetProcAddress(lib, s!("SetTaskmanWindow"))?);
            if !get().is_invalid() || !set(window).as_bool() {
                return None;
            }
            let mut lease = Self {
                window,
                get,
                set,
                changed: false,
            };
            if get() != window || !RegisterShellHookWindow(window).as_bool() {
                return None;
            }
            // The metrics preference enables animated minimize targets. Failure
            // must not discard the shell hook used by focus and view events.
            lease.changed = hidden_icons(true).unwrap_or(false);
            Some(lease)
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        unsafe {
            let _ = DeregisterShellHookWindow(self.window);
            if (self.get)() == self.window {
                if self.changed {
                    let _ = hidden_icons(false);
                }
                let _ = (self.set)(HWND::default());
            }
        }
    }
}

// ARW_HIDE enables Windows' synchronous task-button lookup. Change only this
// session bit, retaining current dimensions, arrangement and persisted settings.
fn hidden_icons(hide: bool) -> Option<bool> {
    let mut metrics = MINIMIZEDMETRICS {
        cbSize: u32::try_from(size_of::<MINIMIZEDMETRICS>()).ok()?,
        ..Default::default()
    };
    let flags = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default();
    let data = Some((&raw mut metrics).cast());
    unsafe { SystemParametersInfoW(SPI_GETMINIMIZEDMETRICS, metrics.cbSize, data, flags) }
        .ok()?;
    if (metrics.iArrange.0 & ARW_HIDE != 0) == hide {
        return Some(false);
    }
    metrics.iArrange.0 ^= ARW_HIDE;
    unsafe { SystemParametersInfoW(SPI_SETMINIMIZEDMETRICS, metrics.cbSize, data, flags) }
        .ok()?;
    Some(true)
}

// The taskman window message uses four signed shorts, unlike the
// public SHELLHOOKINFO used by a ShellProc hook (four LONGs).
#[repr(C)]
struct MinRectRequest {
    hwnd: HWND,
    rc: [i16; 4],
}

#[derive(Default)]
pub(super) struct Targets {
    dock: HWND,
    revision: Option<u64>,
    slots: Vec<(TrackedWindowKey, PixelRect)>,
}

impl Targets {
    pub(super) fn update(
        &mut self,
        dock: WindowHandle,
        revision: u64,
        slots: impl FnOnce() -> Vec<(TrackedWindowKey, PixelRect)>,
    ) -> bool {
        if self.revision != Some(revision) || self.dock != dock.raw() {
            self.slots = slots();
            self.dock = dock.raw();
            self.revision = Some(revision);
            return true;
        }
        false
    }

    pub(super) fn app_command(message: u32, w: WPARAM) -> bool {
        w.0 == HSHELL_APPCOMMAND as usize && message != 0 && MESSAGE.get() == Some(&message)
    }

    pub(super) fn membership(message: u32, w: WPARAM) -> bool {
        matches!(w.0, 1 | 2) && message != 0 && MESSAGE.get() == Some(&message)
    }

    pub(super) fn lifecycle(message: u32, w: WPARAM) -> bool {
        message != 0 && MESSAGE.get() == Some(&message) && nickel_uwu::is_view_event(w.0)
    }

    pub(super) fn attention(message: u32, w: WPARAM) -> Option<bool> {
        if message == 0 || MESSAGE.get() != Some(&message) {
            return None;
        }
        match w.0 {
            0x8006 => Some(true),      // HSHELL_FLASH
            4 | 0x8004 => Some(false), // WINDOWACTIVATED or RUDEAPPACTIVATED
            _ => None,
        }
    }

    pub(super) fn requested(message: u32, w: WPARAM) -> bool {
        w.0 == HSHELL_GETMINRECT as usize && MESSAGE.get() == Some(&message) && message != 0
    }

    pub(super) fn reply(&self, parameter: LPARAM) -> Option<()> {
        // USER marshals the synchronous SHELLHOOKINFO into this callback's
        // stack. Ignore posted messages, out-of-stack addresses and stale HWNDs.
        let (mut low, mut high) = (0, 0);
        unsafe { GetCurrentThreadStackLimits(&raw mut low, &raw mut high) };
        let address = parameter.0.cast_unsigned();
        let info = std::ptr::with_exposed_provenance_mut::<MinRectRequest>(address);
        if !unsafe { InSendMessage() }.as_bool()
            || !info.is_aligned()
            || address < low
            || address.checked_add(size_of::<MinRectRequest>())? > high
        {
            return None;
        }
        let window = unsafe { (*info).hwnd };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
        let (_, slot) = self.slots.iter().find(|(key, _)| {
            key.id.get() == window.0.addr() as u64 && key.process_id == pid
        })?;
        let mut bounds = RECT::default();
        unsafe { GetWindowRect(self.dock, &raw mut bounds) }.ok()?;
        let left = bounds.left.checked_add_unsigned(slot.left)?;
        let top = bounds.top.checked_add_unsigned(slot.top)?;
        let target = [
            i16::try_from(left).ok()?,
            i16::try_from(top).ok()?,
            i16::try_from(left.checked_add_unsigned(slot.width)?).ok()?,
            i16::try_from(top.checked_add_unsigned(slot.height)?).ok()?,
        ];
        unsafe { (*info).rc = target };
        Some(())
    }
}
