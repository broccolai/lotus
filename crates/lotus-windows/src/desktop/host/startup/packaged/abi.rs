//! x64 Windows.ApplicationModel.dll, guarded by registration and SHA-256.
//! See docs/research/windows-26h2.md for the second reviewed build.
//! Treat returned COM references as `IUnknown` until the expected IID is confirmed.
//! Microsoft symbols: `StartupTaskInternalStatics` vtable RVA 9a338,
//! `StartupTaskInternalServer` 974f8, `StartupTaskActivator` 9ddf8. Explorer
//! 26100.8875 uses these interfaces at 1e06c and 1e328. The operation and
//! view IIDs were also checked with `GetIids` and `QueryInterface` on the results.
use std::ffi::c_void;

use windows::core::{HRESULT, HSTRING, IInspectable_Vtbl, IUnknown};
use windows_core::imp::define_interface;

type This = *mut c_void;
type Get<T> = unsafe extern "system" fn(This, *mut T) -> HRESULT;

define_interface!(Statics, StaticsVtbl, 0x9a3392ce_bb67_4d5d_a130_59b6ca9ee5a3);
#[repr(C)]
pub struct StaticsVtbl {
    base: IInspectable_Vtbl,
    get_all: usize,
    pub enabled: Get<Option<IUnknown>>,
}

define_interface!(
    Operation,
    OperationVtbl,
    0x943a94cb_00d0_5bcd_83be_47502a6f2ccd
);
#[repr(C)]
pub struct OperationVtbl {
    base: IInspectable_Vtbl,
    completion: [usize; 2],
    pub results: Get<Option<IUnknown>>,
}

define_interface!(
    AsyncInfo,
    AsyncInfoVtbl,
    0x00000036_0000_0000_c000_000000000046
);
#[repr(C)]
pub struct AsyncInfoVtbl {
    base: IInspectable_Vtbl,
    id: usize,
    pub status: Get<i32>,
    error_code: usize,
    pub cancel: unsafe extern "system" fn(This) -> HRESULT,
}

define_interface!(View, ViewVtbl, 0x887a2f49_8225_56ee_bb8b_98e3e5180472);
#[repr(C)]
pub struct ViewVtbl {
    base: IInspectable_Vtbl,
    pub at: unsafe extern "system" fn(This, u32, *mut Option<IUnknown>) -> HRESULT,
    pub size: Get<u32>,
}

define_interface!(Task, TaskVtbl, 0x22aa83c0_1615_4f47_aaee_a63a926da3af);
#[repr(C)]
pub struct TaskVtbl {
    base: IInspectable_Vtbl,
    before_identity: [usize; 5],
    pub identity: Get<HSTRING>,
    before_state: [usize; 4],
    pub state: Get<i32>,
    set_state: usize,
    pub task_id: Get<HSTRING>,
}

define_interface!(
    Activator,
    ActivatorVtbl,
    0x104ba70f_4eed_4a8e_a5b5_cf4a5b86c218
);
#[repr(C)]
pub struct ActivatorVtbl {
    base: IInspectable_Vtbl,
    pub activate: unsafe extern "system" fn(This, This, *mut u32) -> HRESULT,
}
