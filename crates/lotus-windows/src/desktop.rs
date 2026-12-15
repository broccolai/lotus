use thiserror::Error;
use windows::Win32::System::Shutdown::LockWorkStation;

pub mod host;
mod notification_area;
mod standalone;
pub use notification_area::NotificationArea;
mod tiling;
pub(crate) use tiling::post_shortcut;
pub use tiling::{DesktopAction, Tiling};
mod work_area;
mod worker;
pub use standalone::StandaloneDesktop;
pub use work_area::WorkAreas;

/// A shell experiment must never take ownership from an existing desktop.
/// Check both shell registration and taskbar discovery during shell startup.
pub fn shell_present() -> bool {
    host::desktop_present()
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
