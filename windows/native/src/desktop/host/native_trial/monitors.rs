//! Provide only the desktop-mode services needed by the Windows monitor manager.
//! Windows publishes its own monitor objects to the outer controller. The local
//! hook service is never subscribed to Classic Window Manager or exported.
#![allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    clippy::transmute_ptr_to_ptr,
    reason = "windows-core COM macros"
)]
use std::cell::RefCell;
use std::ffi::c_void;

use windows::Win32::Foundation::{E_INVALIDARG, E_NOINTERFACE, E_NOTIMPL, E_POINTER, S_OK};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IServiceProvider, IServiceProvider_Impl,
};
use windows::Win32::UI::Shell::IProfferService;
use windows::core::{
    GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, Result, implement, interface,
};
use windows_core::IUnknownImpl;

use super::super::material::{
    IImmersiveShellComponent, IImmersiveShellComponent_Impl, Services,
};
use super::{selection, verified};

const EDGE_UI: GUID = GUID::from_u128(0xb2d4644a_a026_4dde_81be_fb471fc419e8);
const PROJECTION: GUID = GUID::from_u128(0xd9cd01a5_a926_412d_a6cd_c3b51c2a9bc8);
const HOOK_SERVICE: GUID = GUID::from_u128(0x4624bd39_5fc3_44a8_a809_163a836e9031);

#[interface("ea9aac7d-0cac-4ceb-981c-4545a28bada2")]
unsafe trait IDesktopMode: IUnknown {
    fn mode(&self, value: *mut i32) -> HRESULT;
}

#[interface("ac2af908-82b1-40b3-a94d-18c2c0ffee84")]
unsafe trait IDesktopModeEvents: IUnknown {
    fn register(&self, listener: *mut c_void, cookie: *mut u32) -> HRESULT;
    fn unregister(&self, cookie: u32) -> HRESULT;
}

#[implement(IServiceProvider, IDesktopMode, IDesktopModeEvents, Agile = false)]
struct Desktop {
    outer: IServiceProvider,
    private: IServiceProvider,
    listeners: RefCell<Vec<Option<IUnknown>>>,
}

impl IDesktopMode_Impl for Desktop_Impl {
    unsafe fn mode(&self, value: *mut i32) -> HRESULT {
        if value.is_null() {
            return E_POINTER;
        }
        // Lotus runs only a classic desktop. Windows reports mode 0 there.
        unsafe {
            value.write(0);
        }
        S_OK
    }
}

impl IDesktopModeEvents_Impl for Desktop_Impl {
    unsafe fn register(&self, listener: *mut c_void, cookie: *mut u32) -> HRESULT {
        let Some(listener) = (unsafe { IUnknown::from_raw_borrowed(&listener) }) else {
            return E_POINTER;
        };
        if cookie.is_null() {
            return E_POINTER;
        }
        // A desktop does not change mode. Retain each listener until unregistration.
        let owned = listener.clone();
        let mut slots = self.listeners.borrow_mut();
        let Ok(id) = u32::try_from(slots.len() + 1) else {
            return E_INVALIDARG;
        };
        slots.push(Some(owned));
        unsafe {
            cookie.write(id);
        }
        S_OK
    }
    unsafe fn unregister(&self, cookie: u32) -> HRESULT {
        let Some(index) = cookie.checked_sub(1) else {
            return E_INVALIDARG;
        };
        let old = self
            .listeners
            .borrow_mut()
            .get_mut(index as usize)
            .and_then(Option::take);
        if old.is_some() {
            S_OK
        } else {
            E_INVALIDARG
        }
    }
}

impl IServiceProvider_Impl for Desktop_Impl {
    fn QueryService(
        &self,
        id: *const GUID,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if out.is_null() || id.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        // COM lends both GUIDs and writable output storage for this call.
        unsafe {
            out.write(std::ptr::null_mut());
        }
        let service = unsafe { *id };
        // This build explicitly permits E_NOTIMPL for these optional services.
        if service == EDGE_UI || service == PROJECTION {
            return Err(E_NOTIMPL.into());
        }
        if service == IDesktopMode::IID {
            let requested = unsafe { *iid };
            if requested != IDesktopMode::IID
                && requested != IDesktopModeEvents::IID
                && requested != IUnknown::IID
            {
                return Err(E_NOINTERFACE.into());
            }
            let this = self.to_interface::<IServiceProvider>();
            return unsafe { this.query(iid, out).ok() };
        }
        if service == selection::ISelection::IID {
            return unsafe { selection::limited().query(iid, out).ok() };
        }
        let provider = if service == HOOK_SERVICE {
            &self.private
        } else {
            &self.outer
        };
        unsafe { (provider.vtable().QueryService)(provider.as_raw(), id, iid, out).ok() }
    }
}

#[implement(IImmersiveShellComponent, Agile = false)]
struct MonitorGroup {
    manager: IImmersiveShellComponent,
    hooks: IImmersiveShellComponent,
    private: IServiceProvider,
    registry: IProfferService,
    provider: RefCell<Option<IServiceProvider>>,
}

pub(super) fn component() -> Result<IUnknown> {
    let private: IServiceProvider = Services::default().into();
    let group = MonitorGroup {
        // The caller verified both classes against the installed Windows build.
        manager: unsafe {
            CoCreateInstance(&verified::MONITORS, None, CLSCTX_INPROC_SERVER)?
        },
        hooks: unsafe { CoCreateInstance(&verified::HOOKS, None, CLSCTX_INPROC_SERVER)? },
        registry: private.cast()?,
        private,
        provider: RefCell::new(None),
    };
    let component: IImmersiveShellComponent = group.into();
    component.cast()
}

impl IImmersiveShellComponent_Impl for MonitorGroup_Impl {
    unsafe fn publish(&self, services: *mut c_void, proffer: *mut c_void) -> HRESULT {
        let Some(outer) = (unsafe { IServiceProvider::from_raw_borrowed(&services) })
        else {
            return E_POINTER;
        };
        if proffer.is_null() {
            return E_POINTER;
        }
        let provider: IServiceProvider = Desktop {
            outer: outer.clone(),
            private: self.private.clone(),
            listeners: RefCell::default(),
        }
        .into();
        let status = unsafe {
            self.hooks
                .publish(self.private.as_raw(), self.registry.as_raw())
        };
        if status.is_err() {
            return status;
        }
        let status = unsafe { self.manager.publish(provider.as_raw(), proffer) };
        if status.is_err() {
            let _ = unsafe { self.hooks.shutdown(self.registry.as_raw()) };
        } else {
            self.provider.replace(Some(provider));
        }
        status
    }
    unsafe fn subscribe(&self, _services: *mut c_void) -> HRESULT {
        let Some(provider) = self.provider.borrow().clone() else {
            return E_POINTER;
        };
        unsafe { self.manager.subscribe(provider.as_raw()) }
    }
    unsafe fn complete(&self) -> HRESULT {
        let status = unsafe { self.manager.complete() };
        if status != E_NOTIMPL {
            return status;
        }
        // The native manager has no completion phase on this build. Validate
        // that subscription populated its public service before declaring ready.
        let Some(provider) = self.provider.borrow().clone() else {
            return E_POINTER;
        };
        match super::monitor_count(&provider) {
            Ok(0) => windows::Win32::Foundation::E_FAIL,
            Ok(count) => {
                super::record_diagnostic(
                    super::LOG,
                    &format!("Published {count} monitors"),
                );
                S_OK
            }
            Err(error) => error.code(),
        }
    }
    unsafe fn unsubscribe(&self, _services: *mut c_void) -> HRESULT {
        let Some(provider) = self.provider.borrow().clone() else {
            return E_POINTER;
        };
        unsafe { self.manager.unsubscribe(provider.as_raw()) }
    }
    unsafe fn shutdown(&self, proffer: *mut c_void) -> HRESULT {
        let result = unsafe { self.manager.shutdown(proffer) };
        let hooks = unsafe { self.hooks.shutdown(self.registry.as_raw()) };
        self.provider.take();
        if result.is_err() {
            result
        } else {
            hooks
        }
    }
}
