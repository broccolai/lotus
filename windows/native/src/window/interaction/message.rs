use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_REMOVE, PeekMessageW, PostQuitMessage,
    PostThreadMessageW, TranslateMessage, WM_INPUT, WM_KEYFIRST, WM_KEYLAST, WM_MOUSEFIRST,
    WM_MOUSELAST, WM_QUIT, WM_TIMER,
};

use crate::WindowHandle;
use crate::window::messages;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkerWake {
    SearchCatalog,
    Update,
    Media,
    Icons,
}

thread_local! {
    static PENDING: Arc<AtomicU8> = Arc::default();
}

/// The queue is only a doorbell. Modal Windows loops may consume thread
/// messages, so the owning thread retains the work until its next drain.
#[derive(Clone)]
pub(crate) struct WorkerSignal {
    target: UiThreadWake,
    pending: Arc<AtomicU8>,
    kind: WorkerWake,
}

impl WorkerSignal {
    pub(crate) fn new(kind: WorkerWake) -> Self {
        Self {
            target: UiThreadWake::current(messages::WORKER_WAKE),
            pending: PENDING.with(Arc::clone),
            kind,
        }
    }

    pub(crate) fn notify(&self) {
        if self.pending.fetch_or(self.kind.bit(), Ordering::Release) == 0 {
            let _ = self.target.wake();
        }
    }
}

impl WorkerWake {
    const fn bit(self) -> u8 {
        1 << self as u8
    }

    /// Clear each bit just before consumption. An interrupted pass leaves
    /// later sources intact, and work arriving during a drain wakes us again.
    pub fn pending() -> impl Iterator<Item = Self> {
        let ready = PENDING.with(|bits| bits.load(Ordering::Acquire));
        [Self::Update, Self::SearchCatalog, Self::Media, Self::Icons]
            .into_iter()
            .filter(move |kind| {
                let mask = kind.bit();
                ready & mask != 0
                    && PENDING
                        .with(|bits| bits.fetch_and(!mask, Ordering::AcqRel) & mask != 0)
            })
    }
}

pub struct NativeMessage(MSG);

impl NativeMessage {
    pub const fn id(&self) -> u32 {
        self.0.message
    }

    pub(crate) const fn parameter(&self) -> usize {
        self.0.wParam.0
    }

    pub(crate) const fn data(&self) -> isize {
        self.0.lParam.0
    }

    pub(crate) const fn screen_point(&self) -> (i32, i32) {
        (self.0.pt.x, self.0.pt.y)
    }

    pub const fn is_thread_message(&self) -> bool {
        self.0.hwnd.0.is_null()
    }

    pub(crate) const fn target_window(&self) -> Option<WindowHandle> {
        if self.is_thread_message() {
            None
        } else {
            Some(WindowHandle::from_raw(self.0.hwnd))
        }
    }

    pub const fn is_continuation(&self) -> bool {
        self.is_thread_message() && self.id() == messages::RUNTIME_CONTINUATION
    }

    pub const fn is_input_wake(&self) -> bool {
        self.is_thread_message() && self.id() == messages::INPUT_WAKE
    }

    pub fn dispatch(&self) {
        unsafe {
            let _ = TranslateMessage(&raw const self.0);
            DispatchMessageW(&raw const self.0);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MessagePumpError;

impl std::error::Error for MessagePumpError {}

impl fmt::Display for MessagePumpError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("GetMessageW failed")
    }
}

pub fn next_message() -> Result<Option<NativeMessage>, MessagePumpError> {
    let mut message = MSG::default();
    match unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 {
        -1 => Err(MessagePumpError),
        0 => Ok(None),
        _ => Ok(Some(NativeMessage(message))),
    }
}

/// Removes one hardware-input or timer message ahead of an internal continuation.
/// Windows otherwise prioritizes the posted continuation queue over both categories.
pub fn take_priority_message() -> Option<NativeMessage> {
    for (first, last) in [
        (WM_KEYFIRST, WM_KEYLAST),
        (WM_MOUSEFIRST, WM_MOUSELAST),
        (WM_INPUT, WM_INPUT),
        (WM_TIMER, WM_TIMER),
    ] {
        let mut message = MSG::default();
        if unsafe { PeekMessageW(&raw mut message, None, first, last, PM_REMOVE) }.as_bool()
        {
            if message.message == WM_QUIT {
                let code = u32::try_from(message.wParam.0).unwrap_or_default();
                unsafe { PostQuitMessage(i32::from_ne_bytes(code.to_ne_bytes())) };
                return None;
            }
            return Some(NativeMessage(message));
        }
    }
    None
}

pub fn request_exit(exit_code: i32) {
    unsafe { PostQuitMessage(exit_code) };
}

pub fn post_runtime_continuation() -> bool {
    UiThreadWake::runtime_continuation().wake()
}

/// A message-only wake target captured by the UI thread for a bounded worker.
#[derive(Clone, Copy, Debug)]
pub struct UiThreadWake {
    thread_id: u32,
    message: u32,
}

impl UiThreadWake {
    pub fn runtime_continuation() -> Self {
        Self::current(messages::RUNTIME_CONTINUATION)
    }

    pub fn settings_persistence() -> Self {
        Self::current(messages::SETTINGS_PERSISTENCE_WAKE)
    }

    fn current(message: u32) -> Self {
        Self {
            thread_id: unsafe { GetCurrentThreadId() },
            message,
        }
    }

    pub fn wake(self) -> bool {
        unsafe { PostThreadMessageW(self.thread_id, self.message, WPARAM(0), LPARAM(0)) }
            .is_ok()
    }
}

pub fn monotonic_millis() -> u64 {
    unsafe { GetTickCount64() }
}
