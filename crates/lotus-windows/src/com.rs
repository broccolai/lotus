use std::marker::PhantomData;
use std::rc::Rc;

use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
};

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
