use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetPropW, RegisterWindowMessageW, RemovePropW, SetPropW,
};
use windows::core::{PCWSTR, w};

pub const CONFIG_MESSAGE_NAME: PCWSTR = w!("Lotus.ShellBridge.Configure.v2");
const REQUEST_PROPERTY: PCWSTR = w!("Lotus.ShellBridge.Request.v2");
const ANCHOR_PROPERTY: PCWSTR = w!("Lotus.ShellBridge.Anchor.v2");
const ACK_PROPERTY: PCWSTR = w!("Lotus.ShellBridge.Acknowledged.v2");
pub const HOOK_EXPORT_NAME: &[u8] = b"lotus_shell_bridge_hook\0";
pub const DISABLE_SENTINEL: isize = isize::MIN;

static CONFIG_MESSAGE: AtomicU32 = AtomicU32::new(0);

pub const fn encode_anchor(x: i32, y: i32) -> isize {
    let [x0, x1, x2, x3] = x.to_ne_bytes();
    let [y0, y1, y2, y3] = y.to_ne_bytes();
    isize::from_ne_bytes([x0, x1, x2, x3, y0, y1, y2, y3])
}

pub(crate) const fn decode_anchor(value: isize) -> (i32, i32) {
    let [x0, x1, x2, x3, y0, y1, y2, y3] = value.to_ne_bytes();
    (
        i32::from_ne_bytes([x0, x1, x2, x3]),
        i32::from_ne_bytes([y0, y1, y2, y3]),
    )
}

pub(crate) fn config_message() -> u32 {
    registered_message(&CONFIG_MESSAGE, CONFIG_MESSAGE_NAME)
}

/// Publishes one configuration for the injected callback, independent of message queues.
pub fn prepare_configuration(owner: HWND, anchor: isize, token: usize) -> bool {
    if token == 0 || token > isize::MAX.cast_unsigned() {
        return false;
    }
    unsafe {
        // Invalidate the previous request before changing its anchor, so a delayed
        // callback cannot pair an old token with new coordinates.
        let _ = RemovePropW(owner, REQUEST_PROPERTY);
        let _ = RemovePropW(owner, ACK_PROPERTY);
        let published = SetPropW(
            owner,
            ANCHOR_PROPERTY,
            Some(HANDLE(anchor.cast_unsigned() as *mut _)),
        )
        .and_then(|()| SetPropW(owner, REQUEST_PROPERTY, Some(HANDLE(token as *mut _))))
        .is_ok();
        if !published {
            let _ = RemovePropW(owner, ANCHOR_PROPERTY);
        }
        published
    }
}

pub fn configuration_acknowledged(owner: HWND, token: usize) -> bool {
    token != 0
        && unsafe { GetPropW(owner, REQUEST_PROPERTY) }.0.addr() == token
        && unsafe { GetPropW(owner, ACK_PROPERTY) }.0.addr() == token
}

pub fn clear_configuration(owner: HWND, token: usize) {
    if token != 0 && unsafe { GetPropW(owner, REQUEST_PROPERTY) }.0.addr() == token {
        unsafe {
            let _ = RemovePropW(owner, REQUEST_PROPERTY);
            let _ = RemovePropW(owner, ANCHOR_PROPERTY);
            let _ = RemovePropW(owner, ACK_PROPERTY);
        }
    }
}

pub(crate) fn configuration_anchor(owner: WPARAM, request: LPARAM) -> Option<(i32, i32)> {
    let token = usize::try_from(request.0)
        .ok()
        .filter(|token| *token != 0)?;
    let owner = HWND(owner.0 as *mut _);
    if unsafe { GetPropW(owner, REQUEST_PROPERTY) }.0.addr() != token {
        return None;
    }
    let anchor = unsafe { GetPropW(owner, ANCHOR_PROPERTY) }
        .0
        .addr()
        .cast_signed();
    (unsafe { GetPropW(owner, REQUEST_PROPERTY) }.0.addr() == token)
        .then(|| decode_anchor(anchor))
}

pub(crate) fn acknowledge(owner: WPARAM, request: LPARAM, success: bool) {
    let Some(token) = usize::try_from(request.0).ok().filter(|token| *token != 0) else {
        return;
    };
    let owner = HWND(owner.0 as *mut _);
    if success && unsafe { GetPropW(owner, REQUEST_PROPERTY) }.0.addr() == token {
        let _ = unsafe { SetPropW(owner, ACK_PROPERTY, Some(HANDLE(token as *mut _))) };
    }
}

fn registered_message(storage: &AtomicU32, name: PCWSTR) -> u32 {
    let current = storage.load(Ordering::Acquire);
    if current != 0 {
        return current;
    }

    let registered = unsafe { RegisterWindowMessageW(name) };
    if registered != 0 {
        let _ =
            storage.compare_exchange(0, registered, Ordering::AcqRel, Ordering::Acquire);
    }
    storage.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests;
