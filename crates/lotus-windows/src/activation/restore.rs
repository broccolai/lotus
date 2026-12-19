use std::cell::Cell;
use std::time::{Duration, Instant};

use lotus_core::window::TrackedWindowKey;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOTOWNER, GW_OWNER, GetAncestor, GetForegroundWindow, GetLastActivePopup,
    GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SW_RESTORE,
    ShowWindowAsync,
};
use windows::core::{BOOL, s, w};

use super::{ActivationCompletion, ActivationError, ensure_current, existing_window};
use crate::diagnostics::record_diagnostic;

#[derive(Clone, Copy)]
pub(super) enum Target {
    Application,
    Exact,
}

#[derive(Clone, Copy, PartialEq)]
struct Popup {
    hwnd: HWND,
    thread: u32,
}

impl Popup {
    fn resolve(owner: HWND, pid: u32) -> Option<Self> {
        let root = unsafe { GetAncestor(owner, GA_ROOTOWNER) };
        if root.0.is_null() {
            return None;
        }
        let hwnd = unsafe { GetLastActivePopup(root) };
        if hwnd == owner
            || hwnd.0.is_null()
            || !unsafe {
                IsWindowVisible(hwnd).as_bool() && IsWindowEnabled(hwnd).as_bool()
            }
        {
            return None;
        }
        let mut cloaked = 0_u32;
        unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4) }
            .ok()?;
        if cloaked != 0 {
            return None;
        }
        let mut actual = 0;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut actual)) };
        if thread == 0 || actual != pid {
            return None;
        }
        // Sharing a root owner does not make a sibling our dialog. Bound the
        // walk in case the ownership chain changes while it is being read.
        let mut current = hwnd;
        for _ in 0..32 {
            current = unsafe { GetWindow(current, GW_OWNER) }.ok()?;
            if current == owner {
                return Some(Self { hwnd, thread });
            }
        }
        None
    }
}

#[derive(Clone, Copy)]
struct Observation {
    window: TrackedWindowKey,
    popup: Option<Popup>,
    started: Instant,
}

// Only the latest UI-thread switch matters. Never retry after the user moves on.
thread_local! {
    static PENDING: Cell<Option<Observation>> = const { Cell::new(None) };
}

pub(super) fn cancel() {
    PENDING.set(None);
}

pub(super) fn pending() -> bool {
    PENDING.get().is_some()
}

type Switch = unsafe extern "system" fn(HWND, BOOL);

fn task_switch() -> Option<Switch> {
    // This export is optional. Resolve it without making Lotus depend on it at load.
    unsafe {
        let module = GetModuleHandleW(w!("user32.dll")).ok()?;
        let address = GetProcAddress(module, s!("SwitchToThisWindow"))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            Switch,
        >(address))
    }
}

pub(super) fn switch(
    window: TrackedWindowKey,
    target: Target,
) -> Result<ActivationCompletion, ActivationError> {
    let switch = task_switch();
    let owner = existing_window(window)?.hwnd;
    let popup = match target {
        Target::Application if switch.is_some() => Popup::resolve(owner, window.process_id),
        _ => None,
    };
    ensure_current(window)?;
    let popup = popup
        .filter(|candidate| Popup::resolve(owner, window.process_id) == Some(*candidate));
    let destination = popup.map_or(owner, |p| p.hwnd);
    let denied = ActivationError::PresentationDenied {
        window,
        operation: "restore",
    };
    if !unsafe { IsWindowEnabled(destination) }.as_bool() {
        ensure_current(window)?;
        return Err(denied);
    }
    ensure_current(window)?;
    if let Some(switch) = switch {
        // CTaskBand::_SwitchToWindow uses TRUE for the classic task switch.
        // Do not race it with a second activation or restore of the same HWND.
        unsafe { switch(destination, BOOL::from(true)) };
        // A dialog switch can leave its separate owner minimized. Explorer
        // restores that owner only on the owned-popup path.
        if popup.is_some()
            && unsafe { IsIconic(owner) }.as_bool()
            && Popup::resolve(owner, window.process_id) == popup
        {
            ensure_current(window)?;
            if !unsafe { ShowWindowAsync(owner, SW_RESTORE) }.as_bool() {
                ensure_current(window)?;
                if unsafe { IsIconic(owner) }.as_bool() {
                    return Err(denied);
                }
            }
        }
    } else if !unsafe { ShowWindowAsync(owner, SW_RESTORE) }.as_bool() {
        ensure_current(window)?;
        return Err(denied);
    }
    ensure_current(window)?;
    PENDING.set(Some(Observation {
        window,
        popup,
        started: Instant::now(),
    }));
    Ok(ActivationCompletion::Requested)
}

/// A late sample cannot distinguish a failed switch from a user who already
/// switched away. Record the observed state without moving focus again.
pub fn poll_restore() {
    let Some(Observation {
        window,
        popup,
        started,
    }) = PENDING.get()
    else {
        return;
    };
    let Ok(existing) = existing_window(window) else {
        cancel();
        return;
    };
    let owner = existing.hwnd;
    let minimized = unsafe { IsIconic(owner) }.as_bool();
    let active = unsafe { GetForegroundWindow() };
    let foreground = active == owner
        || popup.is_some_and(|p| {
            active == p.hwnd
                && Popup::resolve(owner, window.process_id) == Some(p)
                && !unsafe { IsIconic(active) }.as_bool()
        });
    if ensure_current(window).is_err() || (!minimized && foreground) {
        cancel();
    } else if started.elapsed() >= Duration::from_secs(1) {
        cancel();
        record_diagnostic(
            "activation.restore_unconfirmed",
            &format!("window={window:?} minimized={minimized} foreground={foreground}"),
        );
    }
}
