use windows::Win32::System::Shutdown::LockWorkStation;

mod command;
pub use command::{SystemCommand, return_to_windows};
mod hover;
pub use hover::DragHover;
pub mod host;
mod notification_area;
mod show_desktop;
pub use notification_area::NotificationArea;
mod shortcuts;
pub use shortcuts::{DesktopAction, desktop_action};
pub(crate) use shortcuts::{SNIP, post_shortcut};
mod owner;
mod run;
mod work_area;
pub use show_desktop::ShowDesktop;
pub use work_area::WorkAreas;

/// A shell experiment must never take ownership from an existing desktop.
/// Check both shell registration and taskbar discovery during shell startup.
pub fn dock_blocked() -> bool {
    host::competing_desktop()
        || !crate::platform::windows::taskbar::taskbar_windows().is_empty()
}

pub fn shell_present() -> bool {
    host::desktop_present()
        || !crate::platform::windows::taskbar::taskbar_windows().is_empty()
}

pub fn confirm_sign_out(owner: crate::WindowHandle) {
    use windows::Win32::System::Shutdown::{EWX_LOGOFF, ExitWindowsEx, SHUTDOWN_REASON};
    if crate::dialog::confirm_power_action(
        owner,
        "Sign out of Windows now? Save your work first.",
    ) && let Err(error) =
        unsafe { ExitWindowsEx(EWX_LOGOFF, SHUTDOWN_REASON::default()) }
    {
        crate::dialog::show_error(
            owner,
            "Lotus",
            &format!("Could not sign out.\n\n{error}"),
        );
    }
}

pub fn lock() -> windows::core::Result<()> {
    unsafe { LockWorkStation() }
}
