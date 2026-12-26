//! Route launcher and task-switch requests from the verified desktop to the dock.
pub(crate) mod switch;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use lotus_core::input::InputConfig;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CWPSTRUCT, CallNextHookEx, FindWindowExW, GCLP_WNDPROC, GetClassLongPtrW, GetPropW,
    GetShellWindow, GetWindowThreadProcessId, HC_ACTION, HWND_MESSAGE, ISMEX_NOTIFY,
    ISMEX_SEND, InSendMessageEx, PostThreadMessageW, RemovePropW, SMTO_ABORTIFHUNG,
    SMTO_BLOCK, SendMessageTimeoutW, SetPropW, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_CALLWNDPROC, WM_NCDESTROY, WM_NULL,
};
use windows::core::{PCWSTR, w};

use crate::window::interaction::NativeMessage;
use crate::window::messages::DESKTOP_SHORTCUT;

const MARK: PCWSTR = w!("Lotus.StartRoute.v1");
const SEARCH: usize = 0x1_0000;
const NOTIFY: u32 = 0x342;
const WIN: u64 = 8;
fn note(label: &'static str) {
    crate::diagnostics::record_diagnostic("shell.start_route", label);
}

fn owner(window: HWND) -> (u32, u32) {
    let mut pid = 0;
    // SAFETY: Only the scalar identities of a borrowed handle are queried.
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
    (pid, thread)
}

fn receiver(pid: u32) -> Option<HWND> {
    let mut previous = None;
    let mut found = None;
    for _ in 0..64 {
        // SAFETY: Enumerate only message-only receivers of this exact class.
        let Ok(window) = (unsafe {
            FindWindowExW(
                Some(HWND_MESSAGE),
                previous,
                w!("WindowManagementEvents"),
                PCWSTR::null(),
            )
        }) else {
            return found;
        };
        if owner(window).0 == pid && found.replace(window).is_some() {
            return None;
        }
        previous = Some(window);
    }
    None
}

fn marked(window: HWND) -> bool {
    // SAFETY: The property holds a scalar, never a pointer.
    unsafe { GetPropW(window, MARK).0.addr() == 1 }
}

fn mark(window: HWND) -> bool {
    let marker = HANDLE(std::ptr::without_provenance_mut(1));
    // SAFETY: Only mark a window in our own process.
    owner(window).0 == std::process::id()
        && unsafe { SetPropW(window, MARK, Some(marker)).is_ok() }
}

/// Called on the embedded STA after `verify_native_trial` pinned twinui and pcshell.
pub(super) fn attach() {
    // Alt+Tab uses WM_HOTKEY and a verified twinui receiver. Only the
    // private bare-Win packet below depends on the win32kfull layout.
    if let Some(window) = switch::locate() {
        let thread = owner(window).1;
        // SAFETY: Only subclass directly when running on the receiver thread.
        if thread == unsafe { GetCurrentThreadId() } {
            switch::attach(window);
        } else {
            on_owner_thread(window, thread);
        }
    } else {
        note("no switch receiver");
    }

    if super::compatibility::Capability::StartKey
        .require()
        .is_err()
    {
        return note("kernel mismatch");
    }
    let Some(window) = receiver(std::process::id()) else {
        return note("no unique receiver");
    };
    attach_verified(window, true);
}

fn attach_verified(window: HWND, dispatch: bool) {
    // SAFETY: Validate the pinned class on both sides of the STA handoff.
    // No borrowed data is stored. The subclass lives until window teardown.
    unsafe {
        let (process, thread) = owner(window);
        if process != std::process::id() || thread == 0 {
            return note("receiver owner changed");
        }
        let Ok(base) = GetModuleHandleW(w!("twinui.dll")) else {
            return note("receiver module unavailable");
        };
        let procedure = GetClassLongPtrW(window, GCLP_WNDPROC);
        if procedure == 0 {
            return note("receiver procedure unavailable");
        }
        if procedure != base.0.addr() + 0x48e30 {
            return note("receiver procedure mismatch");
        }
        if thread != GetCurrentThreadId() {
            if dispatch {
                return on_owner_thread(window, thread);
            }
            let desktop = owner(GetShellWindow());
            return note(if desktop == (process, thread) {
                "receiver on browser thread"
            } else {
                "receiver on another thread"
            });
        }
        if !SetWindowSubclass(window, Some(listen), 1, 0).as_bool() {
            return note("attach failed");
        }
        if !mark(window) {
            let _ = RemoveWindowSubclass(window, Some(listen), 1);
            return note("receiver mark failed");
        }
    }
    note("route ready");
}

// One controller per desktop. Never pass pointers to the caller's stack.
static PENDING: AtomicUsize = AtomicUsize::new(0);

fn on_owner_thread(window: HWND, thread: u32) {
    if thread == 0 || owner(window) != (std::process::id(), thread) {
        return note("receiver owner changed");
    }
    // SAFETY: A null module restricts this thread-specific callback to Lotus.
    // No global hook, no message interception outside our own process.
    unsafe {
        let Ok(hook) = SetWindowsHookExW(WH_CALLWNDPROC, Some(on_wake), None, thread)
        else {
            return note("receiver dispatch unavailable");
        };
        PENDING.store(window.0.addr(), Ordering::Release);
        let _ = SendMessageTimeoutW(
            window,
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            1000,
            None,
        );
        PENDING.store(0, Ordering::Release);
        if UnhookWindowsHookEx(hook).is_err() {
            note("receiver dispatch cleanup failed");
        }
    }
    if receiver(std::process::id()) == Some(window) && !marked(window) {
        note("receiver dispatch incomplete");
    }
}

unsafe extern "system" fn on_wake(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION.cast_signed() && l.0 != 0 {
        // SAFETY: Windows supplies a CWPSTRUCT for HC_ACTION during this callback.
        let event = unsafe { &*(l.0 as *const CWPSTRUCT) };
        if event.message == WM_NULL
            && !event.hwnd.is_invalid()
            && PENDING
                .compare_exchange(
                    event.hwnd.0.addr(),
                    0,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok()
        {
            if receiver(std::process::id()) == Some(event.hwnd) {
                note("receiver owner dispatch");
                attach_verified(event.hwnd, false);
            } else if switch::locate() == Some(event.hwnd) {
                switch::attach(event.hwnd);
            }
        }
    }
    // SAFETY: Pass the original unmodified message on in every case.
    unsafe { CallNextHookEx(None, code, w, l) }
}

pub(crate) struct TapLease {
    dock: HWND,
    published: bool,
}

impl TapLease {
    // Publish only while the input worker and Search presentation are ready.
    pub(crate) fn refresh(&mut self, ready: bool) -> bool {
        if ready != self.published {
            if ready {
                if !mark(self.dock) {
                    return false;
                }
            } else {
                self.withdraw();
            }
            self.published = ready;
        }
        true
    }

    fn withdraw(&self) {
        if self.published && owner(self.dock).0 == std::process::id() {
            // SAFETY: The input worker owns this property for its lifetime.
            let _ = unsafe { RemovePropW(self.dock, MARK) };
        }
    }
}

impl Drop for TapLease {
    fn drop(&mut self) {
        self.withdraw();
    }
}

// Publish the dock capability independently of desktop lifetime. A replacement
// desktop can use it immediately once it owns the shell and verifies its receiver.
pub(crate) fn configure(config: InputConfig) -> Option<TapLease> {
    if !config.windows_key_search || !super::Supervisor::inherited()?.active_sign_in() {
        return None;
    }
    Some(TapLease {
        dock: super::dock(std::process::id())?,
        published: false,
    })
}

// The hook passes Win through but consumes the other key after successfully
// posting a shortcut. Windows can then report the release as a bare Win tap.
// Both the hook and the Search recipient live in the dock. Keep the desktop
// receiver handling the notification so it cannot fall through to Start.
static CLAIMED_CHORD: AtomicBool = AtomicBool::new(false);

pub(crate) fn begin_windows_press() {
    CLAIMED_CHORD.store(false, Ordering::Release);
}

pub(crate) fn claim_windows_chord() {
    CLAIMED_CHORD.store(true, Ordering::Release);
}

pub fn is_search(message: &NativeMessage) -> bool {
    message.is_thread_message()
        && message.id() == DESKTOP_SHORTCUT
        && message.parameter() == SEARCH
        && super::dock(std::process::id()).is_some_and(marked)
        && !CLAIMED_CHORD.swap(false, Ordering::AcqRel)
}

fn deliver() -> bool {
    deliver_foreground(DESKTOP_SHORTCUT, WPARAM(SEARCH), LPARAM(0))
}

/// The controller already reserves Win+Z before Start. Use that hotkey's
/// foreground permission instead of swallowing a second copy in the dock.
pub(super) fn snap_picker() {
    let target = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if crate::applications::tiling::accepts_shortcut(target) {
        deliver_foreground(
            crate::window::messages::TILE_SHORTCUT,
            WPARAM(0x5a),
            LPARAM(target.0.addr().cast_signed()),
        );
    }
}

fn deliver_foreground(message: u32, command: WPARAM, target: LPARAM) -> bool {
    let Some(host) = super::host() else {
        return false;
    };
    // SAFETY: Only the current, opted-in dock may receive foreground permission.
    // The notification belongs to the desktop process, but Search belongs to the dock.
    unsafe {
        if owner(GetShellWindow()).0 != std::process::id() {
            return false;
        }
        let Ok(pid) = u32::try_from(GetPropW(host, super::RESPONSIVE_DOCK).0.addr()) else {
            return false;
        };
        let Some(dock) = super::dock(pid) else {
            return false;
        };
        let (current, thread) = owner(dock);
        if matches!(pid, 0 | u32::MAX)
            || current != pid
            || thread == 0
            || (message == DESKTOP_SHORTCUT && !marked(dock))
            || GetPropW(dock, super::READY).is_invalid()
        {
            return false;
        }
        if windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid).is_err() {
            note("foreground declined");
            return false;
        }
        PostThreadMessageW(thread, message, command, target).is_ok()
    }
}

fn prefix(address: isize) -> Option<[u64; 4]> {
    if address <= 0 || address % 8 != 0 {
        return None;
    }
    let mut data = [0_u64; 4];
    let mut read = 0;
    let len = size_of_val(&data);
    // SAFETY: lParam is untrusted. Ask Windows to copy a bounded prefix within
    // this process into initialized storage. Never dereference or retain it.
    unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            std::ptr::without_provenance(address.cast_unsigned()),
            (&raw mut data).cast(),
            len,
            Some(&raw mut read),
        )
        .ok()?;
    }
    (read == len).then_some(data)
}

fn dispatch(data: [u64; 4], post: impl FnOnce() -> bool) -> bool {
    matches!(data, [0, 13, _, WIN]) && post()
}

unsafe extern "system" fn listen(
    window: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _value: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        // SAFETY: This callback runs on the owning STA before destruction.
        unsafe {
            let _ = RemovePropW(window, MARK);
            let _ = RemoveWindowSubclass(window, Some(listen), id);
        }
    } else if msg == NOTIFY && w.0 == 0 {
        // SAFETY: Inspect only the current dispatch context.
        let sent = unsafe { InSendMessageEx(None) };
        if sent & (ISMEX_NOTIFY | ISMEX_SEND) != 0
            && let Some(data) = prefix(l.0)
            && dispatch(data, deliver)
        {
            return LRESULT(0);
        }
    }
    // SAFETY: All other messages continue through the original chain unchanged.
    unsafe { DefSubclassProc(window, msg, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_tracks_readiness_and_retires_with_the_worker() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
        };

        struct Window(HWND);
        impl Drop for Window {
            fn drop(&mut self) {
                // SAFETY: The test owns both message-only windows on this thread.
                unsafe { DestroyWindow(self.0).unwrap() };
            }
        }
        let window = || {
            // SAFETY: Built-in class with no borrowed creation parameters.
            Window(unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    None,
                    WINDOW_STYLE::default(),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    None,
                    None,
                )
                .unwrap()
            })
        };
        let dock = window();
        let mut lease = TapLease {
            dock: dock.0,
            published: false,
        };
        for ready in [false, true, true, false, true] {
            assert!(lease.refresh(ready));
            assert_eq!(marked(dock.0), ready);
        }
        drop(lease);
        assert!(!marked(dock.0));
    }

    #[test]
    fn only_a_delivered_bare_win_can_consume_a_notification() {
        for key in 0..=255 {
            for modifiers in 0..=15 {
                let chord = (key << 16) | modifiers;
                let mut posted = false;
                let handled = dispatch([0, 13, 42, chord], || {
                    posted = true;
                    true
                });
                assert_eq!((handled, posted), (chord == WIN, chord == WIN));
            }
        }
        for other in [
            [1, 13, 42, WIN],
            [0, 12, 42, WIN],
            [0, 13, 42, WIN | (1 << 32)],
        ] {
            assert!(!dispatch(other, || panic!()));
        }
        let tap = [0, 13, 42, WIN];
        assert!(!dispatch(tap, || false));
    }

    #[test]
    fn local_copy_rejects_invalid_addresses_and_limits_reads_to_header() {
        let packet = [0_u64, 13, 42, WIN, 99];
        assert_eq!(prefix(packet.as_ptr() as isize), Some([0, 13, 42, WIN]));
        for invalid in [0, -8, 8, 15] {
            assert_eq!(prefix(invalid), None);
        }
    }
}
