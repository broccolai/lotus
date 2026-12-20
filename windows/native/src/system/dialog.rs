use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_YESNO, MessageBoxW,
};
use windows::core::HSTRING;

use crate::{WindowHandle, diagnostics};

pub fn show_error(owner: WindowHandle, title: &str, message: &str) {
    diagnostics::record_message("dialog.error", &format!("{title}: {message}"));
    show_error_for(owner.raw(), title, message);
}

pub fn show_unowned_error(title: &str, message: &str) {
    diagnostics::record_message("dialog.error", &format!("{title}: {message}"));
    show_error_for(HWND::default(), title, message);
}

fn show_error_for(owner: HWND, title: &str, message: &str) {
    let title = HSTRING::from(title);
    let message = HSTRING::from(message);
    unsafe {
        let _ = MessageBoxW(Some(owner), &message, &title, MB_OK | MB_ICONERROR);
    }
}

pub fn confirm_shutdown(owner: WindowHandle) -> bool {
    confirm_power_action(owner, "Shut down this PC now?")
}

pub fn confirm_restart(owner: WindowHandle) -> bool {
    confirm_power_action(owner, "Restart this PC now?")
}

pub(crate) fn confirm_power_action(owner: WindowHandle, message: &str) -> bool {
    let title = HSTRING::from("Lotus");
    let message = HSTRING::from(message);
    unsafe {
        MessageBoxW(
            Some(owner.raw()),
            &message,
            &title,
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES
    }
}
