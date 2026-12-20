//! Disposable 26H2 experiment. No input recording or registration changes.
//! See docs/research/shortcut-routing.md for the inspected message layout.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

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

const MARK: PCWSTR = w!("Lotus.Lab.StartRoute");
const SEARCH: usize = 0x1_0000;
const NOTIFY: u32 = 0x342;
const WIN: u64 = 8;
const CTRL_ESC: u64 = 0x1b_0002;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Observe = 1,
    Route = 2,
}

fn mode() -> Option<Mode> {
    static MODE: OnceLock<Option<Mode>> = OnceLock::new();
    *MODE.get_or_init(|| {
        if !std::env::var("COMPUTERNAME")
            .ok()?
            .eq_ignore_ascii_case("LOTUSLAB")
            || !std::env::var("USERNAME")
                .ok()?
                .eq_ignore_ascii_case("Tester")
        {
            return None;
        }
        let root = std::path::Path::new(r"C:\LotusLab");
        let file = root.join("shortcut-mode.txt");
        if ![root.join("guest-only"), file.clone()].iter().all(|p| {
            p.symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= 64)
        }) {
            return None;
        }
        match std::fs::read_to_string(file).ok()?.trim() {
            "observe" => Some(Mode::Observe),
            "route" => Some(Mode::Route),
            _ => None,
        }
    })
}

pub(crate) fn note(label: &'static str) {
    if mode().is_some() {
        crate::diagnostics::record_diagnostic("shell.shortcut_lab", label);
    }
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

fn marked(window: HWND, expected: Mode) -> bool {
    // SAFETY: The property holds a scalar, never a pointer.
    unsafe { GetPropW(window, MARK).0.addr() == expected as usize }
}

fn mark(window: HWND, value: Mode) -> bool {
    let marker = HANDLE(std::ptr::without_provenance_mut(value as usize));
    // SAFETY: Only mark a window in our own process.
    owner(window).0 == std::process::id()
        && unsafe { SetPropW(window, MARK, Some(marker)).is_ok() }
}

/// Called on the embedded STA after `verify_native_trial` pinned twinui and pcshell.
pub(super) fn attach() {
    let Some(mode) = mode() else {
        return;
    };
    let kernel = [
        0x78, 0xfd, 0x66, 0xf8, 0xdb, 0x8f, 0x12, 0x0f, 0x92, 0x1c, 0x16, 0x29, 0x15, 0x38,
        0x87, 0xc8, 0xd0, 0xe7, 0xb4, 0xd4, 0x00, 0x70, 0xdf, 0x6c, 0xd2, 0x7e, 0xef, 0xe2,
        0xa3, 0xd6, 0xfa, 0x37,
    ];
    if super::verified::verify(&[], "win32kfull.sys", kernel).is_err() {
        return note("kernel mismatch");
    }
    let Some(window) = receiver(std::process::id()) else {
        return note("no unique receiver");
    };
    attach_verified(window, mode, true);
}

fn attach_verified(window: HWND, mode: Mode, dispatch: bool) {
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
                return on_owner_thread(window, thread, mode);
            }
            let desktop = owner(GetShellWindow());
            return note(if desktop == (process, thread) {
                "receiver on browser thread"
            } else {
                "receiver on another thread"
            });
        }
        if !SetWindowSubclass(window, Some(listen), 1, mode as usize).as_bool() {
            return note("attach failed");
        }
        if !mark(window, mode) {
            let _ = RemoveWindowSubclass(window, Some(listen), 1);
            return note("receiver mark failed");
        }
    }
    note(if mode == Mode::Observe {
        "observer ready"
    } else {
        "route ready"
    });
}

// One controller per disposable desktop. The target is a scalar identity,
// never a pointer to a caller's stack. A late callback cannot reuse a request.
static PENDING: AtomicUsize = AtomicUsize::new(0);

fn on_owner_thread(window: HWND, thread: u32, mode: Mode) {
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
    if !marked(window, mode) {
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
            && let Some(mode) = mode()
            && receiver(std::process::id()) == Some(event.hwnd)
        {
            note("receiver owner dispatch");
            attach_verified(event.hwnd, mode, false);
        }
    }
    // SAFETY: Pass the original unmodified message on in every case.
    unsafe { CallNextHookEx(None, code, w, l) }
}

pub(crate) struct TapLease(HWND);

impl Drop for TapLease {
    fn drop(&mut self) {
        if owner(self.0).0 == std::process::id() {
            // SAFETY: The single input worker owns this property for its lifetime.
            let _ = unsafe { RemovePropW(self.0, MARK) };
        }
    }
}

pub(crate) fn configure(mut config: InputConfig) -> (InputConfig, Option<TapLease>) {
    let Some(mode) = mode() else {
        return (config, None);
    };
    if config.windows_key_search
        && let Some(host) = super::Supervisor::inherited()
        && host.active_sign_in()
        && let Some(shell) = host.owned_shell()
        && receiver(owner(shell).0).is_some_and(|w| marked(w, mode))
        && let Some(dock) = super::dock(std::process::id())
        && mark(dock, mode)
    {
        config.windows_key_search = false;
        note("legacy tap disabled");
        return (config, Some(TapLease(dock)));
    }
    note("legacy input unchanged");
    (config, None)
}

pub fn is_search(message: &NativeMessage) -> bool {
    message.is_thread_message()
        && message.id() == DESKTOP_SHORTCUT
        && message.parameter() == SEARCH
        && mode() == Some(Mode::Route)
        && super::dock(std::process::id()).is_some_and(|w| marked(w, Mode::Route))
}

fn deliver() -> bool {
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
            || !marked(dock, Mode::Route)
            || GetPropW(dock, super::READY).is_invalid()
        {
            return false;
        }
        if windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid).is_err() {
            note("foreground declined");
            return false;
        }
        PostThreadMessageW(thread, DESKTOP_SHORTCUT, WPARAM(SEARCH), LPARAM(0)).is_ok()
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

fn dispatch(
    data: [u64; 4],
    route: bool,
    post: impl FnOnce() -> bool,
) -> (bool, Option<&'static str>) {
    match data {
        [0, 13, _, WIN] if route && post() => (true, Some("tap queued")),
        [0, 13, _, WIN] if route => (false, Some("tap declined")),
        [0, 13, _, WIN] => (false, Some("tap observed")),
        [0, 13, _, CTRL_ESC] => (false, Some("ctrl escape observed")),
        [_, 13, _, _] => (false, Some("other shell hotkey")),
        _ => (false, None),
    }
}

unsafe extern "system" fn listen(
    window: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    value: usize,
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
        {
            let (handled, label) = dispatch(data, value == Mode::Route as usize, deliver);
            if let Some(label) = label {
                note(label);
            }
            if handled {
                return LRESULT(0);
            }
        } else {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| note("unclassified delivery"));
        }
    }
    // SAFETY: All other messages continue through the original chain unchanged.
    unsafe { DefSubclassProc(window, msg, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_delivered_bare_win_can_consume_a_notification() {
        for key in 0..=255 {
            for modifiers in 0..=15 {
                let chord = (key << 16) | modifiers;
                let mut posted = false;
                let (handled, _) = dispatch([0, 13, 42, chord], true, || {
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
            assert!(!dispatch(other, true, || panic!()).0);
        }
        let tap = [0, 13, 42, WIN];
        assert!(!dispatch(tap, false, || panic!()).0);
        assert!(!dispatch(tap, true, || false).0);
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
