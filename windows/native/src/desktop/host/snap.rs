//! Keep Shell Snap available to the immersive controller even when Lotus
//! handles placement. Removing the service can terminate the desktop during
//! controller startup with `IMSC_E_SHELL_COMPONENT_STARTUP_FAILURE`.
use std::sync::atomic::{AtomicBool, Ordering};

use lotus_core::settings::{SettingsStore, decode_settings};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETDOCKMOVING, SPI_GETSNAPSIZING, SPI_GETWINARRANGING, SPI_SETDOCKMOVING,
    SPI_SETSNAPSIZING, SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SystemParametersInfoW,
};
use windows::core::BOOL;

use crate::diagnostics::{record_diagnostic, record_message};

const LOG: &str = "shell.snap";
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub(super) fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

// The master switch also controls dragging a maximized window to restore it.
// Only the edge placement and resize gestures compete with Lotus.
pub(super) fn arranging() -> Option<bool> {
    Some(
        read(SPI_GETWINARRANGING)?
            && (read(SPI_GETDOCKMOVING)? || read(SPI_GETSNAPSIZING)?),
    )
}

fn read(action: SYSTEM_PARAMETERS_INFO_ACTION) -> Option<bool> {
    let mut value = BOOL::default();
    // SAFETY: GET writes one BOOL into the caller's buffer.
    unsafe {
        SystemParametersInfoW(
            action,
            0,
            Some((&raw mut value).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()?;
    Some(value.as_bool())
}

fn write(action: SYSTEM_PARAMETERS_INFO_ACTION, enabled: bool) -> bool {
    // These switches take a scalar BOOL. Supply both forms for Windows
    // builds that consume uiParam, then verify through the paired GET.
    unsafe {
        SystemParametersInfoW(
            action,
            u32::from(enabled),
            enabled.then(|| std::ptr::without_provenance_mut(1)),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok()
}

// Keep a single lease across dock restarts and desktop child replacement.
#[derive(Default)]
pub(super) struct Session {
    moving: bool,
    sizing: bool,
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
        let mut session = Self::default();
        if read(SPI_GETWINARRANGING)? {
            let moving = read(SPI_GETDOCKMOVING)?;
            let sizing = read(SPI_GETSNAPSIZING)?;
            if moving {
                session.moving = write(SPI_SETDOCKMOVING, false);
            }
            if sizing {
                session.sizing = write(SPI_SETSNAPSIZING, false);
            }
        }
        if arranging() != Some(false) {
            record_message(LOG, "Cannot pause Windows snap gestures, declining tiling");
            return None;
        }
        ACTIVE.store(true, Ordering::Release);
        record_diagnostic(
            LOG,
            "Lotus placement, Windows edge snapping off for this session",
        );
        Some(session)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
        for (changed, get, set) in [
            (self.moving, SPI_GETDOCKMOVING, SPI_SETDOCKMOVING),
            (self.sizing, SPI_GETSNAPSIZING, SPI_SETSNAPSIZING),
        ] {
            if changed
                && read(get) != Some(true)
                && (!write(set, true) || read(get) != Some(true))
            {
                record_message(LOG, "Could not restore Windows snap gesture");
            }
        }
    }
}
