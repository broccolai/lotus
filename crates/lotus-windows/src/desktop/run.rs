//! The automation `FileRun` method sends a command back to the shell.
//! As the shell, open the Windows dialog itself on a short-lived UI thread.
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, MOD_WIN, RegisterHotKey, UnregisterHotKey, VK_R,
};
use windows::Win32::UI::Shell::{REST_NORUN, SHRestricted};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, HICON, SetForegroundWindow,
};
use windows::core::{PCSTR, PCWSTR, w};

use super::owner::Owner;
use crate::diagnostics::record_diagnostic;
use crate::platform::windows::display::nearest_display;

static OPEN: AtomicBool = AtomicBool::new(false);

pub(super) const HOTKEY: i32 = 0x191;

pub(super) fn register(window: HWND) -> bool {
    // Let Windows arbitrate the shortcut and grant foreground activation.
    unsafe {
        RegisterHotKey(
            Some(window),
            HOTKEY,
            MOD_WIN | MOD_NOREPEAT,
            u32::from(VK_R.0),
        )
    }
    .is_ok()
}

pub(super) fn unregister(window: HWND) {
    let _ = unsafe { UnregisterHotKey(Some(window), HOTKEY) };
}

pub(super) fn show_run_dialog() {
    if OPEN.swap(true, Ordering::AcqRel) {
        return;
    }
    if std::thread::Builder::new()
        .name("lotus-run".into())
        .spawn(|| {
            if let Err(error) = open() {
                record_diagnostic("desktop.run", &error.to_string());
            }
            OPEN.store(false, Ordering::Release);
        })
        .is_err()
    {
        OPEN.store(false, Ordering::Release);
        record_diagnostic("desktop.run", "Could not start the Run dialog thread");
    }
}

fn open() -> Result<(), crate::NativeError> {
    type RunFileDialog =
        unsafe extern "system" fn(HWND, HICON, PCWSTR, PCWSTR, PCWSTR, u32);
    // Explorer's _RunFileDlg on 26100 passes 0x104 for a shell-owned dialog.
    const SHELL_RUN_FLAGS: u32 = 0x104;
    let directory = std::env::var_os("USERPROFILE").map(windows::core::HSTRING::from);
    // SAFETY: Shell32 is a static import. Ordinal 61 is RunFileDlg on the
    // supported Windows build. The dialog borrows the directory until it closes.
    unsafe {
        if SHRestricted(REST_NORUN) != 0 {
            return Ok(());
        }
        let module = GetModuleHandleW(w!("shell32.dll"))?;
        let ordinal = PCSTR(std::ptr::without_provenance(61));
        let function = GetProcAddress(module, ordinal)
            .ok_or_else(windows::core::Error::from_thread)?;
        let run: RunFileDialog = std::mem::transmute(function);
        let area = nearest_display(GetForegroundWindow())?.work_area;
        let owner = Owner::new(area.left, area.bottom.saturating_sub(1))?;
        let _ = SetForegroundWindow(owner.0);
        run(
            owner.0,
            HICON::default(),
            directory
                .as_ref()
                .map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr())),
            PCWSTR::null(),
            PCWSTR::null(),
            SHELL_RUN_FLAGS,
        );
    }
    Ok(())
}
