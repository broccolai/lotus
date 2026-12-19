//! Start the default Windows controller on the embedded host STA.
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, interface};

const BUILDER: GUID = GUID::from_u128(0xc71c41f1_ddad_42dc_a8fc_f5bfc61df957);

// Only the prefixes used by this host. Builder2's first method selects a
// scenario. Always request the original builder, whose first method is Create.
#[interface("1c56b3e4-e6ea-4ced-8a74-73b72c6bd435")]
unsafe trait IBuilder: IUnknown {
    fn create(&self, out: *mut Option<IController>) -> HRESULT;
}

#[interface("d6948331-eaf5-4365-86ac-d8d1d03b4600")]
pub(crate) unsafe trait IController: IUnknown {
    fn start(&self) -> HRESULT;
}

pub(crate) fn start_immersive_shell_controller() -> Result<IController, String> {
    // SAFETY: The host initializes COM and retains the returned controller
    // on this STA until the message pump stops.
    let builder: IBuilder =
        unsafe { CoCreateInstance(&BUILDER, None, CLSCTX_INPROC_SERVER) }
            .map_err(|error| format!("create shell builder: {error}"))?;
    if builder.vtable().create as usize != crate::symbols::CREATE_CONTROLLER.address()? {
        return Err("builder vtable does not match its loaded symbols".into());
    }
    let mut controller = None;
    // SAFETY: The exact module symbol matches the method. Create writes
    // one owned interface reference into the initially null output.
    unsafe { builder.create(&raw mut controller) }
        .ok()
        .map_err(|error| format!("create controller: {error}"))?;
    let controller = controller.ok_or("builder returned a null controller")?;
    if controller.vtable().start as usize != crate::symbols::START_CONTROLLER.address()? {
        return Err("controller vtable does not match its loaded symbols".into());
    }
    // SAFETY: Verified Start on this controller takes no parameters.
    unsafe { controller.start() }
        .ok()
        .map_err(|error| format!("start controller: {error}"))?;
    Ok(controller)
}
