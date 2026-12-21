//! Windows calls this immutable COM object on its own component thread.
//! The 12 slots match the inspected build of `IImmersiveShellCreationBehavior`.
//! Never inherit Explorer's taskbar, app lifecycle or per-monitor UI list.
#![allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    clippy::transmute_ptr_to_ptr,
    reason = "windows-core COM macros"
)]
use std::ffi::c_void;

use windows::Win32::Foundation::{E_INVALIDARG, E_NOINTERFACE, E_POINTER, S_OK};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{
    GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, implement, interface,
};

#[cfg(debug_assertions)]
use super::lab::components;
use super::{LOG, record_diagnostic, verified};
#[cfg(not(debug_assertions))]
fn components() -> &'static [(GUID, &'static str)] {
    &COMPONENTS
}

pub(super) const COMPONENTS: [(GUID, &str); 7] = [
    (verified::MESSAGES, "window messages"),
    (verified::MONITORS, "monitor manager"),
    (verified::SETTINGS, "settings cache"),
    (verified::ENVIRONMENT, "windowing environment"),
    (verified::NOTIFICATIONS, "monitor notifications"),
    (verified::ACRYLIC, "acrylic policy"),
    // WinRT delayed image providers need the Windows broker even when
    // SetContent and Flush both succeed. See docs/native-clipboard.md.
    (verified::BROKER_HOST, "immersive shell broker host"),
];

#[interface("ac46f07f-3544-48d9-b2d3-f57b388ae361")]
pub(super) unsafe trait ISelection: IUnknown {
    fn begin(&self) -> HRESULT;
    fn end(&self) -> HRESULT;
    fn created(&self, shell: *mut c_void) -> HRESULT;
    fn count(&self, out: *mut u32) -> HRESULT;
    fn create(&self, index: u32, iid: *const GUID, out: *mut *mut c_void) -> HRESULT;
    fn enabled(&self, index: u32, yes: *mut i32, class: *mut GUID) -> HRESULT;
    fn display_count(&self, kind: i32, out: *mut u32) -> HRESULT;
    fn display_create(
        &self,
        kind: i32,
        index: u32,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT;
    fn display_enabled(&self, kind: i32, index: u32, yes: *mut i32) -> HRESULT;
}

#[implement(ISelection)]
struct Selection;

pub(super) fn limited() -> ISelection {
    Selection.into()
}

impl ISelection_Impl for Selection_Impl {
    unsafe fn begin(&self) -> HRESULT {
        record_diagnostic(LOG, "Component thread entered");
        S_OK
    }
    unsafe fn end(&self) -> HRESULT {
        S_OK
    }
    unsafe fn created(&self, shell: *mut c_void) -> HRESULT {
        if shell.is_null() {
            return E_POINTER;
        }
        record_diagnostic(LOG, "Windows service provider created");
        S_OK
    }
    unsafe fn count(&self, out: *mut u32) -> HRESULT {
        // All outputs here are borrowed COM out parameters valid only for this call.
        if out.is_null() {
            return E_POINTER;
        }
        unsafe {
            out.write(u32::try_from(components().len()).unwrap_or_default());
        }
        S_OK
    }
    unsafe fn enabled(&self, index: u32, yes: *mut i32, class: *mut GUID) -> HRESULT {
        if yes.is_null() || class.is_null() {
            return E_POINTER;
        }
        unsafe {
            yes.write(0);
            class.write(GUID::zeroed());
        }
        let Some(&(id, _)) = components().get(index as usize) else {
            return E_INVALIDARG;
        };
        unsafe {
            class.write(id);
            yes.write(1);
        }
        S_OK
    }
    unsafe fn create(
        &self,
        index: u32,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if out.is_null() {
            return E_POINTER;
        }
        unsafe {
            out.write(std::ptr::null_mut());
        }
        let Some(iid) = (unsafe { iid.as_ref() }) else {
            return E_POINTER;
        };
        if *iid != IUnknown::IID {
            return E_NOINTERFACE;
        }
        let Some(&(class, name)) = components().get(index as usize) else {
            return E_INVALIDARG;
        };
        record_diagnostic(LOG, &format!("Creating {name}"));
        // The controller requests IUnknown and assumes ownership of one reference.
        let instance = if class == verified::MONITORS {
            super::monitors::component()
        } else {
            unsafe {
                CoCreateInstance::<_, IUnknown>(
                    &raw const class,
                    None,
                    CLSCTX_INPROC_SERVER,
                )
            }
        };
        match instance {
            Ok(instance) => {
                unsafe {
                    out.write(instance.into_raw());
                }
                record_diagnostic(LOG, &format!("Created {name}"));
                S_OK
            }
            Err(error) => error.code(),
        }
    }
    unsafe fn display_count(&self, _kind: i32, out: *mut u32) -> HRESULT {
        if out.is_null() {
            return E_POINTER;
        }
        unsafe {
            out.write(0);
        }
        S_OK
    }
    unsafe fn display_create(
        &self,
        _kind: i32,
        _index: u32,
        _iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if out.is_null() {
            return E_POINTER;
        }
        unsafe {
            out.write(std::ptr::null_mut());
        }
        E_INVALIDARG
    }
    unsafe fn display_enabled(&self, _kind: i32, _index: u32, yes: *mut i32) -> HRESULT {
        if yes.is_null() {
            return E_POINTER;
        }
        unsafe {
            yes.write(0);
        }
        E_INVALIDARG
    }
}
