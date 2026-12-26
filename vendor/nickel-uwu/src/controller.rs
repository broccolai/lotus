//! Start the Windows controller on the embedded host STA.
use std::ffi::c_void;
use std::sync::OnceLock;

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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Components {
    #[cfg(feature = "diagnostics")]
    Unfiltered,
    Standalone,
    Embedded {
        replace_snap: bool,
    },
}

pub(crate) fn start_immersive_shell_controller(
    components: Components,
) -> Result<IController, String> {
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
    match components {
        #[cfg(feature = "diagnostics")]
        Components::Unfiltered => {}
        Components::Standalone | Components::Embedded { .. } => {
            filter_components(&controller, components)?;
        }
    }
    // SAFETY: Verified Start on this controller takes no parameters.
    unsafe { controller.start() }
        .ok()
        .map_err(|error| format!("start controller: {error}"))?;
    Ok(controller)
}

const TOUCH_KEYBOARD_UI: GUID = GUID::from_u128(0xf580a09b_ea6e_4d83_9a03_add6cb756ab3);
// On 26100.10248 this optional view listener twice passed a null wrapper
// to FrameFactory during view destruction. Omit it before it subscribes.
// Its table index changed between Windows builds. Match only the class.
const GAMING_OVERLAY: GUID = GUID::from_u128(0x7ab267ea_2def_418f_9751_37f9c3fff9cd);
const SHELL_SNAP: GUID = GUID::from_u128(0x19227dc0_fc88_4aaa_8c2d_a0db913aa2ff);

impl Components {
    fn excludes(self, class: GUID) -> bool {
        class == TOUCH_KEYBOARD_UI
            || matches!(self, Self::Embedded { replace_snap }
                if class == GAMING_OVERLAY || (replace_snap && class == SHELL_SNAP))
    }
}
type ShouldCreate =
    unsafe extern "system" fn(*mut c_void, u32, *mut i32, *mut GUID) -> HRESULT;

// COM can retain the behavior beyond Start, including on an error path.
// Keep its verified original and private table alive for the process lifetime.
struct CreationPolicy {
    components: Components,
    original: ShouldCreate,
    table: [usize; 12],
}
static POLICY: OnceLock<CreationPolicy> = OnceLock::new();

unsafe extern "system" fn select_component(
    this: *mut c_void,
    index: u32,
    enabled: *mut i32,
    class: *mut GUID,
) -> HRESULT {
    let Some(policy) = POLICY.get() else {
        return windows::Win32::Foundation::E_UNEXPECTED;
    };
    // SAFETY: Forward the original arguments unchanged. Only inspect the class
    // when Windows returned a selected component and both outputs are valid.
    let result = unsafe { (policy.original)(this, index, enabled, class) };
    if result == HRESULT(0) && !enabled.is_null() && !class.is_null() {
        unsafe {
            if enabled.read() != 0 {
                let selected = class.read();
                if policy.components.excludes(selected) {
                    enabled.write(0);
                }
            }
        }
    }
    result
}

fn filter_components(
    controller: &IController,
    components: Components,
) -> Result<(), String> {
    // CImmersiveShellController stores the behavior COM interface at +0x60
    // in the validated layout. The builder has already installed it before returning.
    // SAFETY: This private offset was verified against the matching PDB and
    // the controller stays alive throughout setup.
    let behavior = unsafe {
        controller
            .as_raw()
            .cast::<u8>()
            .add(0x60)
            .cast::<*mut c_void>()
            .read()
    };
    if behavior.is_null() {
        return Err("builder did not install creation behavior".into());
    }
    // SAFETY: The live COM interface begins with a valid vtable pointer.
    let original_vtable = unsafe { behavior.cast::<*const usize>().read() };
    if original_vtable.is_null() {
        return Err("missing creation behavior vtable".into());
    }
    // The behavior interface has 12 slots in the validated layout. Slot 8 is
    // CImmersiveShellCreationBehavior::ShouldCreateComponent.
    let method = unsafe { original_vtable.add(8).read() };
    if method != crate::symbols::SHOULD_CREATE.address()? {
        return Err("creation behavior vtable does not match its loaded symbols".into());
    }
    let policy = POLICY.get_or_init(|| {
        // SAFETY: The verified method belongs to this exact 12-slot interface.
        let mut table = unsafe { original_vtable.cast::<[usize; 12]>().read() };
        table[8] = select_component as *const () as usize;
        CreationPolicy {
            components,
            original: unsafe { std::mem::transmute::<usize, ShouldCreate>(method) },
            table,
        }
    });
    if policy.original as usize != method || policy.components != components {
        return Err("creation behavior changed within this process".into());
    }
    // SAFETY: Only this controller's behavior is updated before Start, on
    // its owning STA. The shared Windows table is never modified.
    unsafe { behavior.cast::<*const usize>().write(policy.table.as_ptr()) };
    Ok(())
}
