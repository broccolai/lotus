use std::cell::Cell;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use lotus_shell_bridge::{
    CONFIG_MESSAGE_NAME, DISABLE_SENTINEL, HOOK_EXPORT_NAME, clear_configuration,
    configuration_acknowledged, encode_anchor, prepare_configuration,
};
use windows::Win32::Foundation::{FreeLibrary, HINSTANCE, HMODULE, HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetWindowThreadProcessId, HHOOK, HOOKPROC, RegisterWindowMessageW,
    SEND_MESSAGE_TIMEOUT_FLAGS, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_CALLWNDPROC,
};
use windows::core::{HSTRING, PCSTR};

const MESSAGE_TIMEOUT_MILLISECONDS: u32 = 250;
static NEXT_REQUEST_TOKEN: AtomicUsize = AtomicUsize::new(1);

pub(crate) struct ShellBridgeLease {
    module: HMODULE,
    hook: HHOOK,
    window: HWND,
    owner: HWND,
    message: u32,
    request_token: Cell<usize>,
}

impl ShellBridgeLease {
    pub(crate) fn attach(window: HWND, owner: HWND) -> Option<Self> {
        let thread_id = trusted_shell_thread(window)?;
        let path = crate::bridge_cache::cached_bridge_path(
            crate::bridge_cache::BridgeBinary::ShellHost,
        )?;
        let path = HSTRING::from(path.as_os_str());

        let module = unsafe { LoadLibraryW(&path) }.ok()?;
        let procedure =
            unsafe { GetProcAddress(module, PCSTR::from_raw(HOOK_EXPORT_NAME.as_ptr())) };
        let Some(procedure) = procedure else {
            let _ = unsafe { FreeLibrary(module) };
            return None;
        };
        let hook_procedure: HOOKPROC = unsafe { std::mem::transmute(procedure) };
        let Ok(hook) = (unsafe {
            SetWindowsHookExW(
                WH_CALLWNDPROC,
                hook_procedure,
                Some(HINSTANCE(module.0)),
                thread_id,
            )
        }) else {
            let _ = unsafe { FreeLibrary(module) };
            return None;
        };

        let message = unsafe { RegisterWindowMessageW(CONFIG_MESSAGE_NAME) };
        if message == 0 {
            if unsafe { UnhookWindowsHookEx(hook) }.is_ok() {
                let _ = unsafe { FreeLibrary(module) };
            }
            return None;
        }

        Some(Self {
            module,
            hook,
            window,
            owner,
            message,
            request_token: Cell::new(0),
        })
    }

    pub(crate) fn configure(&self, anchor_x: i32, anchor_y: i32) -> bool {
        self.send(Some((anchor_x, anchor_y)))
    }

    fn send(&self, anchor: Option<(i32, i32)>) -> bool {
        let request = if let Some((x, y)) = anchor {
            let Ok(token) = NEXT_REQUEST_TOKEN.try_update(
                Ordering::Relaxed,
                Ordering::Relaxed,
                |token| (token < isize::MAX.cast_unsigned()).then(|| token + 1),
            ) else {
                return false;
            };
            if !prepare_configuration(self.owner, encode_anchor(x, y), token) {
                return false;
            }
            self.request_token.set(token);
            token.cast_signed()
        } else {
            DISABLE_SENTINEL
        };
        send_configuration(self.window, self.owner, self.message, request)
            && (anchor.is_none()
                || configuration_acknowledged(self.owner, self.request_token.get()))
    }
}

impl Drop for ShellBridgeLease {
    fn drop(&mut self) {
        let _ = self.send(None);
        clear_configuration(self.owner, self.request_token.get());
        if unsafe { UnhookWindowsHookEx(self.hook) }.is_ok() {
            let _ = unsafe { FreeLibrary(self.module) };
        }
    }
}

fn send_configuration(
    window: HWND,
    owner: HWND,
    message: u32,
    configuration: isize,
) -> bool {
    let outcome = unsafe {
        SendMessageTimeoutW(
            window,
            message,
            WPARAM(owner.0.addr()),
            LPARAM(configuration),
            SEND_MESSAGE_TIMEOUT_FLAGS(SMTO_ABORTIFHUNG.0),
            MESSAGE_TIMEOUT_MILLISECONDS,
            None,
        )
    };
    outcome.0 != 0
}

fn trusted_shell_thread(window: HWND) -> Option<u32> {
    let mut class_name = [0_u16; 64];
    let length = unsafe { GetClassNameW(window, &mut class_name) };
    let length = usize::try_from(length).ok()?;
    let class_name = String::from_utf16_lossy(&class_name[..length]);
    if class_name != "ControlCenterWindow" {
        return None;
    }

    let mut process_id = 0;
    let thread_id = unsafe { GetWindowThreadProcessId(window, Some(&raw mut process_id)) };
    if thread_id == 0 || process_id == 0 {
        return None;
    }

    let actual = crate::window_tracker::process_image_path(process_id)?;
    let system_root = env::var_os("SystemRoot")?;
    let expected = PathBuf::from(system_root)
        .join("System32")
        .join("ShellHost.exe");
    same_windows_path(&actual, &expected).then_some(thread_id)
}

fn same_windows_path(left: &Path, right: &Path) -> bool {
    left.as_os_str()
        .to_string_lossy()
        .eq_ignore_ascii_case(&right.as_os_str().to_string_lossy())
}
