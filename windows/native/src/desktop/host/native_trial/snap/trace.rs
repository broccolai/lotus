#![allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    reason = "windows-core COM macros"
)]
use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;

use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER};
use windows::Win32::System::Com::{IServiceProvider, IServiceProvider_Impl};
use windows::core::{GUID, Interface, Result, implement};

const APPLICATION_MANAGER: GUID = GUID::from_u128(0xbf63999f_7411_40da_861c_df72c0ffee84);
const REQUESTED: GUID = GUID::from_u128(0xa63390e7_2828_46fb_9af0_fe36eae5bae0);

#[implement(IServiceProvider, Agile = false)]
pub(super) struct Trace(pub(super) IServiceProvider, pub(super) Rc<Cell<bool>>);

impl IServiceProvider_Impl for Trace_Impl {
    fn QueryService(
        &self,
        id: *const GUID,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if id.is_null() || iid.is_null() || out.is_null() {
            return Err(E_POINTER.into());
        }
        // Both IDs are borrowed for this call. Forward the original output pointer.
        let status =
            unsafe { (self.0.vtable().QueryService)(self.0.as_raw(), id, iid, out) };
        let (service, requested) = unsafe { (*id, *iid) };
        if status == E_NOINTERFACE
            && service == APPLICATION_MANAGER
            && requested == REQUESTED
        {
            self.1.set(true);
        }
        if status.is_err() {
            super::log(&format!("service {service:?} iid {requested:?} {status:?}"));
        }
        status.ok()
    }
}
