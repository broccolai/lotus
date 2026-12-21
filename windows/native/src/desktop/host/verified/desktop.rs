//! Shell32 desktop exports are a pair. The cookie belongs to the same STA.
use std::ffi::c_void;

use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{BOOL, PCSTR, w};

use super::super::compatibility::Capability;

type Create = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
type Pump = unsafe extern "system" fn(*mut c_void) -> BOOL;

pub(in crate::desktop::host) struct DesktopApi {
    pub(in crate::desktop::host) create: Create,
    pub(in crate::desktop::host) pump: Pump,
}

impl DesktopApi {
    pub(in crate::desktop::host) fn resolve() -> super::Result<Self> {
        Capability::DesktopView.require()?;
        // SAFETY: Shell32 is linked for the process lifetime. The verified
        // x64 image defines these ordinals with the two signatures above.
        let module = unsafe { GetModuleHandleW(w!("shell32.dll"))? };
        let ordinal = |id| {
            unsafe { GetProcAddress(module, PCSTR(std::ptr::without_provenance(id))) }
                .ok_or("Missing desktop export")
        };
        let create: Create = unsafe { std::mem::transmute(ordinal(200)?) };
        let pump: Pump = unsafe { std::mem::transmute(ordinal(201)?) };

        Ok(Self { create, pump })
    }
}
