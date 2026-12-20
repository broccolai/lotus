use std::marker::PhantomData;
use std::rc::Rc;

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::core::PWSTR;

use crate::NativeError;

/// Owns one STA initialization on the current thread.
///
/// Keep this guard alive until the thread's COM objects and message loop finish.
/// An existing MTA is rejected because shell handlers may require an STA.
pub struct SingleThreadedApartment {
    _thread: PhantomData<Rc<()>>,
}

impl SingleThreadedApartment {
    pub fn enter() -> Result<Self, NativeError> {
        Self::initialize().map_err(NativeError::from)
    }

    fn initialize() -> windows::core::Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        Ok(Self {
            _thread: PhantomData,
        })
    }
}

impl Drop for SingleThreadedApartment {
    fn drop(&mut self) {
        // S_OK and S_FALSE both acquire an initialization that must be balanced.
        unsafe { CoUninitialize() };
    }
}

/// Accept an existing MTA for operations that support either apartment model.
pub(crate) struct ComApartment {
    _owned: Option<SingleThreadedApartment>,
}

impl ComApartment {
    pub(crate) fn enter() -> Option<Self> {
        let owned = match SingleThreadedApartment::initialize() {
            Ok(guard) => Some(guard),
            Err(error) if error.code() == RPC_E_CHANGED_MODE => None,
            Err(_) => return None,
        };
        Some(Self { _owned: owned })
    }
}

/// Decode and release a string returned by a shell API.
///
/// # Safety
/// Transfer sole ownership of a NUL-terminated UTF-16 string allocated by the COM task allocator.
pub(crate) unsafe fn take_task_string(
    value: PWSTR,
) -> Result<String, std::string::FromUtf16Error> {
    let text = unsafe { value.to_string() };
    unsafe { CoTaskMemFree(Some(value.0.cast())) };
    text
}
