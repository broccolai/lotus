use std::sync::atomic::Ordering;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};

use super::{Shared, health};
use crate::diagnostics::responsiveness::InputFailOpenReason;

pub(super) fn request_controller_stop(shared: &Shared) {
    shared.stopping.store(true, Ordering::Release);
    let _ = health::enter_fail_open(shared, InputFailOpenReason::Shutdown);
    let _ = health::request_cleanup(shared);
    request_stop(shared.worker_thread.load(Ordering::Acquire));
}

pub(super) fn request_stop(thread_id: u32) {
    if thread_id != 0 {
        let _ = unsafe { PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}
