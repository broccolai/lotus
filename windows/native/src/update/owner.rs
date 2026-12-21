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
    pub(super) fn is_running(self) -> Result<bool, UpdateInstallError> {
        Ok(capture_owner(self.process_id)? == Some(self))
    }
}

// A legacy fixed launcher waits for its direct child. Check both process
// lifetimes around the image lookup so a recycled PID cannot attest to dispatch.
pub(super) fn launched_by(launcher: &std::path::Path) -> Option<UpdateOwner> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    let child = capture_owner(std::process::id()).ok()??;
    // SAFETY: The snapshot is owned until enumeration ends. Both APIs write
    // only to the initialized PROCESSENTRY32W with its matching size.
    let snapshot =
        ProcessHandle(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?);
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).ok()?,
        ..Default::default()
    };
    unsafe { Process32FirstW(snapshot.0, &raw mut entry) }.ok()?;
    while entry.th32ProcessID != child.process_id {
        unsafe { Process32NextW(snapshot.0, &raw mut entry) }.ok()?;
    }
    let parent = capture_owner(entry.th32ParentProcessID).ok()??;
    let path = crate::applications::window_tracker::process_image_path(parent.process_id)?;
    (parent.creation_time <= child.creation_time
        && super::paths_equal(&path, launcher)
        && parent.is_running().ok()?)
    .then_some(parent)
}

struct ProcessHandle(HANDLE);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
