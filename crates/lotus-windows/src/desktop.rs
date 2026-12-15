use thiserror::Error;
use windows::Win32::System::Shutdown::LockWorkStation;

mod notification_area;
mod standalone;
pub use notification_area::NotificationArea;
mod worker;
pub use standalone::StandaloneDesktop;

/// A shell experiment must never take ownership from an existing desktop.
/// Check both shell registration and taskbar discovery during shell startup.
pub fn shell_present() -> bool {
    !unsafe { windows::Win32::UI::WindowsAndMessaging::GetShellWindow() }.is_invalid()
        || !crate::platform::windows::taskbar::taskbar_windows().is_empty()
}

#[derive(Debug, Error)]
pub enum ShowDesktopError {
    #[error("The Show Desktop worker is unavailable")]
    WorkerUnavailable,
    #[error("Lotus could not create its Show Desktop worker: {0}")]
    Thread(#[from] std::io::Error),
}

/// Queue the shell's desktop toggle without injecting or releasing physical keys.
pub fn toggle() -> Result<(), ShowDesktopError> {
    worker::request_toggle()
}

pub fn lock() -> windows::core::Result<()> {
    unsafe { LockWorkStation() }
}
