//! Keep Shell Snap available to the immersive controller even when Lotus
//! handles placement. Removing the service can terminate the desktop during
//! controller startup with `IMSC_E_SHELL_COMPONENT_STARTUP_FAILURE`.
use std::sync::atomic::{AtomicBool, Ordering};

use lotus_core::settings::{SettingsStore, decode_settings};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETWINARRANGING, SPI_SETWINARRANGING, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SystemParametersInfoW,
};
use windows::core::BOOL;

use crate::diagnostics::{record_diagnostic, record_message};

const LOG: &str = "shell.snap";
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub(super) fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

pub(super) fn arranging() -> Option<bool> {
    let mut value = BOOL::default();
    // SAFETY: GET writes one BOOL into the caller's buffer.
    unsafe {
        SystemParametersInfoW(
            SPI_GETWINARRANGING,
            0,
            Some((&raw mut value).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()?;
    Some(value.as_bool())
}

fn set_arranging(enabled: bool) -> bool {
    // On 26300.10251 SET reads uiParam. Passing TRUE only in pvParam
    // returns success but leaves arrangement disabled. Always read back.
    // SAFETY: No buffer, profile write or broadcast is needed for this SET.
    unsafe {
        SystemParametersInfoW(
            SPI_SETWINARRANGING,
            u32::from(enabled),
            None,
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok()
}

// Keep a single lease across dock restarts and desktop child replacement.
pub(super) struct Session {
    changed: bool,
}

impl Session {
    pub(super) fn begin() -> Option<Self> {
        let requested = super::profile_directory()
            .map(SettingsStore::new)
            .and_then(|store| std::fs::read_to_string(store.settings_path()).ok())
            .and_then(|text| decode_settings(&text).ok())
            .is_some_and(|settings| settings.tiling_enabled);
        if !requested || super::ending_session() || super::another_desktop(0) {
            record_diagnostic(LOG, "Windows placement");
            return None;
        }
        let Some(enabled) = arranging() else {
            record_message(
                LOG,
                "Cannot read window arrangement, keeping Windows placement",
            );
            return None;
        };
        if enabled && !set_arranging(false) {
            record_message(
                LOG,
                "Cannot pause window arrangement, keeping Windows placement",
            );
            return None;
        }
        let session = Self { changed: enabled };
        if arranging() != Some(false) {
            record_message(
                LOG,
                "Window arrangement change unconfirmed, declining tiling",
            );
            return None;
        }
        ACTIVE.store(true, Ordering::Release);
        record_diagnostic(
            LOG,
            "Lotus placement, Windows arrangement off for this session",
        );
        Some(session)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
        if self.changed && arranging() != Some(true) {
            if !set_arranging(true) || arranging() != Some(true) {
                record_message(LOG, "Could not restore Windows arrangement");
            } else {
                record_diagnostic(LOG, "Restored Windows arrangement");
            }
        }
    }
}
