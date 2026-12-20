use std::ffi::c_void;

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IClassFactory};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{GUID, HRESULT, HSTRING, Interface, s};

use super::{IImmersiveShellComponent, Result, verified};

const VIEWS: GUID = GUID::from_u128(0xfddb1402_6a7d_4044_b85b_3ac449824be8);
const TABLET: GUID = GUID::from_u128(0x5c9ea9aa_5541_49c5_97c4_781b1e720f5c);
const MULTITASKING: GUID = GUID::from_u128(0x4d56df98_e082_4bf4_9a09_df655d8427b6);
const EVENTS: GUID = GUID::from_u128(0x0cd069cf_ac9b_41f4_9571_3a95a62c36a1);
const POSITIONER: GUID = GUID::from_u128(0xc5d947c2_55c7_496c_9eaa_878702941b7e);
const OPERATIONS: GUID = GUID::from_u128(0xe7a8f97b_ca27_413b_851b_af50345ecc63);
const SNAP: GUID = GUID::from_u128(0x19227dc0_fc88_4aaa_8c2d_a0db913aa2ff);
const INPUT: GUID = GUID::from_u128(0x43a1bb0e_2ce9_405c_8799_12e7d7550d3f);
const MEDIATOR: GUID = GUID::from_u128(0x188890a9_efc6_4b11_8e76_d8579f739e86);

pub(super) const CANDIDATES: [(&str, GUID); 10] = [
    ("views", VIEWS),
    ("tablet", TABLET),
    ("multitasking", MULTITASKING),
    ("events", EVENTS),
    ("positioner", POSITIONER),
    ("operations", OPERATIONS),
    ("snap", SNAP),
    ("input", INPUT),
    ("hooks", verified::HOOKS),
    ("mediator", MEDIATOR),
];

// Only these candidates enter SubscribeToServices. In particular, never
// subscribe the hook, raw input or Multitasking View components.
pub(super) const LOCAL: [GUID; 4] = [POSITIONER, OPERATIONS, MEDIATOR, SNAP];
pub(super) const VIEW_MANAGER: GUID = VIEWS;

pub(super) fn verify() -> Result<()> {
    verified::verify_twinui(&[TABLET, EVENTS, INPUT])?;
    verified::verify_pcshell(&[VIEWS, MULTITASKING, SNAP, MEDIATOR])
}

type GetClass =
    unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;

pub(super) fn create(class: GUID) -> Result<IImmersiveShellComponent> {
    if class == verified::MONITORS {
        return Ok(super::super::monitors::component()?.cast()?);
    }
    if class != POSITIONER && class != OPERATIONS {
        return Ok(unsafe {
            CoCreateInstance(&raw const class, None, CLSCTX_INPROC_SERVER)?
        });
    }
    // Unregistered classes in the already verified environment component's DLL.

    let path = super::super::super::windows_directory()?
        .join("System32")
        .join("twinui.pcshell.dll");
    let module = unsafe { GetModuleHandleW(&HSTRING::from(path.as_os_str()))? };
    let export = unsafe { GetProcAddress(module, s!("DllGetClassObject")) }
        .ok_or("Missing class factory")?;
    let get_class: GetClass = unsafe { std::mem::transmute(export) };
    let mut raw = std::ptr::null_mut();
    unsafe { get_class(&raw const class, &IClassFactory::IID, &raw mut raw).ok()? };
    if raw.is_null() {
        return Err("Empty class factory".into());
    }
    let factory = unsafe { IClassFactory::from_raw(raw) };
    Ok(unsafe { factory.CreateInstance(None)? })
}
