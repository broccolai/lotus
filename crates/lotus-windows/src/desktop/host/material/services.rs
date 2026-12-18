//! Private to one STA. No global service registration or system shell announcement.
#![allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    reason = "windows-core COM implementation macro"
)]

use std::cell::RefCell;
use std::ffi::c_void;

use windows::Win32::Foundation::{E_INVALIDARG, E_NOINTERFACE, E_POINTER};
use windows::Win32::System::Com::{IServiceProvider, IServiceProvider_Impl};
use windows::Win32::UI::Shell::{IProfferService, IProfferService_Impl};
use windows::core::{GUID, Interface, Ref, Result, implement};

struct Entry {
    service: GUID,
    provider: IServiceProvider,
}

// Both components run in this thread's dispatcher. Never expose the map to
// other apartments as an agile object, or borrow it across external COM calls.
#[implement(IServiceProvider, IProfferService, Agile = false)]
#[derive(Default)]
pub(crate) struct Services(RefCell<Vec<Option<Entry>>>);

impl IProfferService_Impl for Services_Impl {
    fn ProfferService(
        &self,
        id: *const GUID,
        provider: Ref<'_, IServiceProvider>,
    ) -> Result<u32> {
        // The caller keeps the GUID and interface alive until return.
        let service = unsafe { id.as_ref() }.copied().ok_or(E_POINTER)?;
        let provider = provider.ok()?.clone();
        let mut entries = self.0.borrow_mut();
        let cookie = u32::try_from(entries.len() + 1).map_err(|_| E_INVALIDARG)?;
        entries.push(Some(Entry { service, provider }));
        Ok(cookie)
    }

    fn RevokeService(&self, cookie: u32) -> Result<()> {
        let index = cookie.checked_sub(1).ok_or(E_INVALIDARG)? as usize;
        let entry = self
            .0
            .borrow_mut()
            .get_mut(index)
            .and_then(Option::take)
            .ok_or(E_INVALIDARG)?;
        drop(entry);
        Ok(())
    }
}

impl IServiceProvider_Impl for Services_Impl {
    fn QueryService(
        &self,
        id: *const GUID,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        // COM supplies writable output storage and two borrowed GUIDs.
        if out.is_null() || id.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *out = std::ptr::null_mut() };
        let service = unsafe { *id };
        let provider = self
            .0
            .borrow()
            .iter()
            .rev()
            .flatten()
            .find(|entry| entry.service == service)
            .map(|entry| entry.provider.clone())
            .ok_or(E_NOINTERFACE)?;
        // Forward the exact IID. The provider transfers one owned reference.
        unsafe { (provider.vtable().QueryService)(provider.as_raw(), id, iid, out).ok() }
    }
}
