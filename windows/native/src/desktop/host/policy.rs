//! Observe effective DWM policy independently of the user's saved preference.
use std::time::Instant;

use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{s, w};

use crate::diagnostics::record_diagnostic;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Policy {
    Enabled,
    Disabled,
    NoData,
    Missing,
    Denied,
    Unexpected,
    Unavailable,
    Failed(u32),
}

impl Policy {
    pub(super) fn read() -> Self {
        // WNF_IMSN_TRANSPARENCYPOLICY on Windows 11. No subscription or publication.
        const NAME: u64 = 0x0F95_0324_A3BC_4035;
        type Query = unsafe extern "system" fn(
            *const u64,
            *const (),
            *const (),
            *mut u32,
            *mut u32,
            *mut u32,
        ) -> u32;
        let Some(proc) = (unsafe { GetModuleHandleW(w!("ntdll.dll")) })
            .ok()
            .and_then(|module| unsafe {
                GetProcAddress(module, s!("NtQueryWnfStateData"))
            })
        else {
            return Self::Unavailable;
        };
        let query: Query = unsafe { std::mem::transmute(proc) };
        let (mut stamp, mut value, mut size) = (0, 0, 4);
        // The synchronous query receives exactly one DWORD of writable storage.
        let status = unsafe {
            query(
                &NAME,
                std::ptr::null(),
                std::ptr::null(),
                &raw mut stamp,
                &raw mut value,
                &raw mut size,
            )
        };
        match (status, size, value) {
            (0, 4, 1) => Self::Enabled,
            (0, 4, 0) => Self::Disabled,
            (0, 0, _) => Self::NoData,
            (0, _, _) => Self::Unexpected,
            (0xC000_0022, _, _) => Self::Denied,
            (0xC000_0034, _, _) => Self::Missing,
            _ => Self::Failed(status),
        }
    }
}

/// Sample at startup milestones and only briefly poll for delayed publication.
pub struct SessionProbe {
    start: Instant,
    previous: Option<Policy>,
    ready: bool,
    settled: bool,
}

impl SessionProbe {
    pub(crate) fn transparency_enabled() -> bool {
        Policy::read() == Policy::Enabled
    }

    pub fn begin() -> Self {
        let mut probe = Self {
            start: Instant::now(),
            previous: None,
            ready: false,
            settled: false,
        };
        probe.sample("before-desktop");
        probe
    }

    pub fn sample(&mut self, phase: &'static str) {
        self.record(phase, Policy::read());
    }

    pub fn missing_policy(&self) -> bool {
        matches!(self.previous, Some(Policy::Missing | Policy::NoData))
    }

    pub fn tick(&mut self, ready: bool) {
        if ready && !self.ready {
            self.ready = true;
            self.sample("dock-ready");
        }
        if self.settled {
            return;
        }
        if self.start.elapsed().as_secs() >= 30 {
            self.settled = true;
            self.sample("settled");
            return;
        }
        let policy = Policy::read();
        if self.previous != Some(policy) {
            self.record("changed", policy);
        }
    }

    fn record(&mut self, phase: &str, policy: Policy) {
        self.previous = Some(policy);
        record_diagnostic(
            "shell.material",
            &format!(
                "phase={phase} elapsed_ms={} policy={policy:?} shell_window={} competing={}",
                self.start.elapsed().as_millis(),
                super::desktop_present(),
                super::competing_desktop()
            ),
        );
    }
}
