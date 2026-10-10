use thiserror::Error;
use windows::Win32::System::Shutdown::LockWorkStation;

mod worker;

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
