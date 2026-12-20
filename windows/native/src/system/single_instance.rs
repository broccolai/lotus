use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::{PCWSTR, w};

use crate::NativeError;

pub struct SingleInstance {
    mutex: HANDLE,
}

impl SingleInstance {
    /// Lease shared with Setup. The supervisor holds it across dock restarts.
    pub fn acquire_shell_lease() -> Result<Option<Self>, NativeError> {
        let mutex = unsafe {
            CreateMutexW(None, false, w!(r"Local\Lotus.Standalone.Maintenance"))?
        };
        match unsafe { WaitForSingleObject(mutex, 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Some(Self { mutex })),
            result => {
                let error = windows::core::Error::from_thread();
                unsafe { CloseHandle(mutex)? };
                if result == WAIT_TIMEOUT {
                    Ok(None)
                } else {
                    Err(error.into())
                }
            }
        }
    }

    pub fn acquire(
        mode: crate::system::startup::StartupMode,
    ) -> Result<Option<Self>, NativeError> {
        // The standalone lab can run on a separate Win32 desktop in this same
        // logon session. It has its own settings and never owns Explorer.
        let name = if mode == crate::system::startup::StartupMode::StandaloneShell {
            w!(r"Local\Lotus.Standalone.SingleInstance")
        } else {
            w!(r"Local\Lotus.Preview.SingleInstance")
        };
        Self::acquire_named(name)
    }

    pub fn acquire_supervisor() -> Result<Option<Self>, NativeError> {
        Self::acquire_named(w!(r"Local\Lotus.Supervisor.SingleInstance"))
    }

    fn acquire_named(name: PCWSTR) -> Result<Option<Self>, NativeError> {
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
