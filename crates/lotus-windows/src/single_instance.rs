use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex};
use windows::core::w;

use crate::NativeError;

pub struct SingleInstance {
    mutex: HANDLE,
}

impl SingleInstance {
    pub fn acquire(mode: crate::startup::StartupMode) -> Result<Option<Self>, NativeError> {
        // The standalone lab can run on a separate Win32 desktop in this same
        // logon session. It has its own settings and never owns Explorer.
        let name = if mode == crate::startup::StartupMode::StandaloneShell {
            w!(r"Local\Lotus.Standalone.SingleInstance")
        } else {
            w!(r"Local\Lotus.Dock.SingleInstance")
        };
        let mutex = unsafe { CreateMutexW(None, true, name)? };
        let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;

        if already_exists {
            unsafe { CloseHandle(mutex)? };
            return Ok(None);
        }

        Ok(Some(Self { mutex }))
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.mutex);
            let _ = CloseHandle(self.mutex);
        }
    }
}
