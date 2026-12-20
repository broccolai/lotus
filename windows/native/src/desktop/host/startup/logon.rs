//! The dock can be replaced within a supervisor, and Winlogon can replace
//! the supervisor within a sign-in. Only the first batch owns startup.
use std::os::windows::io::{FromRawHandle, OwnedHandle};

use windows::Win32::Foundation::{HANDLE, LUID};
use windows::Win32::Security::{
    GetTokenInformation, TOKEN_QUERY, TOKEN_STATISTICS, TokenStatistics,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, REG_CREATED_NEW_KEY, REG_OPTION_VOLATILE,
    RegCloseKey, RegCreateKeyExW,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::{
    REST_NOCURRENTUSERRUN, REST_NOLOCALMACHINERUN, SHRestricted,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CLEANBOOT};
use windows::core::{HSTRING, PCWSTR, Result};

use super::LOG;
use crate::diagnostics::{record_diagnostic, record_error};

pub(super) struct RunPolicy {
    pub user: bool,
    pub machine: bool,
}

impl RunPolicy {
    pub fn read() -> Self {
        // Explorer applies the user Run restriction to packaged tasks too.
        // Startup folders remain a separate source with their own approvals.
        let policy = Self {
            user: unsafe { SHRestricted(REST_NOCURRENTUSERRUN) } == 0,
            machine: unsafe { SHRestricted(REST_NOLOCALMACHINERUN) } == 0,
        };
        if !policy.user || !policy.machine {
            record_diagnostic(
                LOG,
                &format!("Run policy user={} machine={}", policy.user, policy.machine),
            );
        }
        policy
    }
}

pub(super) fn safe_mode() -> bool {
    // Explorer skips the startup worker in both Safe Mode variants.
    if unsafe { GetSystemMetrics(SM_CLEANBOOT) } != 0 {
        record_diagnostic(LOG, "Safe Mode, skipped startup");
        return true;
    }
    false
}

pub(super) fn claim_startup() -> bool {
    match claim() {
        Ok(true) => true,
        Ok(false) => {
            record_diagnostic(LOG, "startup already claimed for this logon");
            false
        }
        Err(error) => {
            // A locked-down profile must still get its normal startup apps.
            // The supervisor's first-frame guard still prevents dock replays.
            record_error("desktop.startup.claim", &error);
            true
        }
    }
}

fn claim() -> Result<bool> {
    let LUID {
        HighPart: high,
        LowPart: low,
    } = logon_id()?;
    // Session numbers can be reused. The authentication ID is unique until
    // reboot. Keep the matching key volatile and outside Explorer's state.
    let name = HSTRING::from(format!(r"Software\Lotus.SignIn\{high:08x}{low:08x}"));
    let mut key = HKEY::default();
    let mut disposition =
        windows::Win32::System::Registry::REG_CREATE_KEY_DISPOSITION::default();
    // SAFETY: Both outputs are writable. Creation and the existence check
    // are atomic. Closing the handle leaves the key until hive unload.
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &name,
            None,
            PCWSTR::null(),
            REG_OPTION_VOLATILE,
            KEY_QUERY_VALUE,
            None,
            &raw mut key,
            Some(&raw mut disposition),
        )
        .ok()?;
        let _ = RegCloseKey(key);
    }
    Ok(disposition == REG_CREATED_NEW_KEY)
}

pub(super) fn elevated() -> Result<bool> {
    use windows::Win32::Security::{TOKEN_ELEVATION, TokenElevation};
    let mut elevation = TOKEN_ELEVATION::default();
    let mut written = 0;
    let mut token = HANDLE::default();
    // SAFETY: Query our own process token and close it on every exit.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token)?;
        let _owner = OwnedHandle::from_raw_handle(token.0);
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            u32::try_from(size_of::<TOKEN_ELEVATION>()).expect("fixed size"),
            &raw mut written,
        )?;
    }
    Ok(elevation.TokenIsElevated != 0)
}

fn logon_id() -> Result<LUID> {
    let mut token = HANDLE::default();
    let mut stats = TOKEN_STATISTICS::default();
    let mut written = 0;
    // SAFETY: Only query this process's own logon identity. The token is
    // owned locally and the output is the fixed-size TokenStatistics type.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token)?;
        let _owner = OwnedHandle::from_raw_handle(token.0);
        GetTokenInformation(
            token,
            TokenStatistics,
            Some((&raw mut stats).cast()),
            u32::try_from(size_of::<TOKEN_STATISTICS>()).map_err(|_| {
                windows::core::Error::from_hresult(windows::Win32::Foundation::E_INVALIDARG)
            })?,
            &raw mut written,
        )?;
    }
    Ok(stats.AuthenticationId)
}
