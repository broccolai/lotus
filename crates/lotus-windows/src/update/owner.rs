use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_PARAMETER, FILETIME, HANDLE, WAIT_FAILED, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    WaitForSingleObject,
};
use windows::core::HRESULT;

use super::UpdateInstallError;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct UpdateOwner {
    process_id: u32,
    creation_time: u64,
}

pub(super) fn capture_owner(
    process_id: u32,
) -> Result<Option<UpdateOwner>, UpdateInstallError> {
    let process = match unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            process_id,
        )
    } {
        Ok(handle) => ProcessHandle(handle),
        Err(error) if error.code() == HRESULT::from_win32(ERROR_INVALID_PARAMETER.0) => {
            return Ok(None);
        }
        Err(error) => return Err(UpdateInstallError::OwnerQuery(error.into())),
    };
    match unsafe { WaitForSingleObject(process.0, 0) } {
        WAIT_OBJECT_0 => return Ok(None),
        WAIT_TIMEOUT => {}
        WAIT_FAILED => {
            return Err(UpdateInstallError::OwnerQuery(
                windows::core::Error::from_thread().into(),
            ));
        }
        status => {
            return Err(UpdateInstallError::OwnerWaitStatus {
                process_id,
                status: status.0,
            });
        }
    }
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        GetProcessTimes(
            process.0,
            &raw mut creation,
            &raw mut exit,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .map_err(|error| UpdateInstallError::OwnerQuery(error.into()))?;
    Ok(Some(UpdateOwner {
        process_id,
        creation_time: (u64::from(creation.dwHighDateTime) << 32)
            | u64::from(creation.dwLowDateTime),
    }))
}

impl UpdateOwner {
    pub(super) fn ensure_exited(self) -> Result<(), UpdateInstallError> {
        if capture_owner(self.process_id)? == Some(self) {
            return Err(UpdateInstallError::JournalBusy);
        }
        Ok(())
    }

    pub(super) fn is_current(self) -> Result<bool, UpdateInstallError> {
        Ok(capture_owner(std::process::id())? == Some(self))
    }
}

struct ProcessHandle(HANDLE);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_requires_the_live_process_incarnation() {
        let owner = capture_owner(std::process::id()).unwrap().unwrap();
        assert!(owner.is_current().unwrap());
        assert!(matches!(
            owner.ensure_exited(),
            Err(UpdateInstallError::JournalBusy)
        ));
        let reused_id = UpdateOwner {
            creation_time: owner.creation_time.wrapping_add(1),
            ..owner
        };
        assert!(!reused_id.is_current().unwrap());
        reused_id.ensure_exited().unwrap();
    }
}
