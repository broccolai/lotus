//! Private Windows 11 interfaces, confined to a disposable, explicitly started
//! helper. Reject unexamined component binaries before entering either vtable.
#![allow(
    clippy::transmute_ptr_to_ptr,
    reason = "windows-core interface expansion"
)]
use std::ffi::c_void;

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IServiceProvider,
};
use windows::Win32::UI::Shell::IProfferService;
use windows::core::{HRESULT, IUnknown, IUnknown_Vtbl, Interface, interface};

use super::super::verified::{ACRYLIC, MESSAGES};
use super::Result;
use super::services::Services;
use crate::diagnostics::record_diagnostic;

// The controller queries this IID after creation. Slot 5
// is a separate completion phase, before unsubscription and shutdown.
#[interface("e67ad469-a445-4371-82a5-7a5cefa85fc4")]
pub(crate) unsafe trait IImmersiveShellComponent: IUnknown {
    pub(crate) fn publish(&self, services: *mut c_void, proffer: *mut c_void) -> HRESULT;
    pub(crate) fn subscribe(&self, services: *mut c_void) -> HRESULT;
    pub(crate) fn complete(&self) -> HRESULT;
    pub(crate) fn unsubscribe(&self, services: *mut c_void) -> HRESULT;
    pub(crate) fn shutdown(&self, proffer: *mut c_void) -> HRESULT;
}

pub(super) struct Components {
    instances: Vec<IImmersiveShellComponent>,
    subscribed: usize,
    provider: IServiceProvider,
    proffer: IProfferService,
}

impl Components {
    pub(super) fn start(parent: &super::Supervisor) -> Result<Self> {
        super::super::compatibility::Capability::Material.require()?;
        // Hashing can take long enough for another policy owner to appear.
        if !parent.active_sign_in() || super::ending_session() {
            return Err("Sign-in ended during component verification".into());
        }
        super::require_missing_policy()?;
        let provider: IServiceProvider = Services::default().into();
        let mut active = Self {
            instances: Vec::new(),
            subscribed: 0,
            proffer: provider.cast()?,
            provider,
        };
        let services = active.provider.as_raw();
        // Both provider interfaces are retained until after reverse teardown.
        // Publish before subscribing so components can query one another.
        for (name, class) in [("messages", MESSAGES), ("acrylic", ACRYLIC)] {
            record_diagnostic("shell.components", &format!("publishing {name}"));
            let component: IImmersiveShellComponent =
                unsafe { CoCreateInstance(&raw const class, None, CLSCTX_INPROC_SERVER)? };
            unsafe { component.publish(services, active.proffer.as_raw()).ok()? };
            active.instances.push(component);
        }
        for component in &active.instances {
            record_diagnostic(
                "shell.components",
                &format!("subscribing index={}", active.subscribed),
            );
            unsafe { component.subscribe(services).ok()? };
            active.subscribed += 1;
        }
        for component in &active.instances {
            unsafe { component.complete().ok()? };
        }
        Ok(active)
    }
}

impl Drop for Components {
    fn drop(&mut self) {
        // Only undo completed phases, including on partial startup.
        for component in self.instances[..self.subscribed].iter().rev() {
            let _ = unsafe { component.unsubscribe(self.provider.as_raw()) };
        }
        for component in self.instances.iter().rev() {
            let _ = unsafe { component.shutdown(self.proffer.as_raw()) };
        }
    }
}
