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

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{
        APTTYPE_CURRENT, APTTYPE_MAINSTA, APTTYPE_MTA, APTTYPE_STA, APTTYPEQUALIFIER_NONE,
        COINIT_MULTITHREADED, CoGetApartmentType,
    };

    use super::*;

    fn has_sta() -> bool {
        let mut apartment = APTTYPE_CURRENT;
        let mut qualifier = APTTYPEQUALIFIER_NONE;
        unsafe { CoGetApartmentType(&raw mut apartment, &raw mut qualifier) }.is_ok()
            && matches!(apartment, APTTYPE_STA | APTTYPE_MAINSTA)
    }

    #[test]
    fn nested_guards_balance_both_successful_initializations() {
        std::thread::spawn(|| {
            assert!(!has_sta());
            let outer = SingleThreadedApartment::enter().unwrap();
            assert!(has_sta());
            let inner = SingleThreadedApartment::enter().unwrap();
            drop(inner);
            assert!(has_sta());
            drop(outer);
            assert!(!has_sta());
        })
        .join()
        .unwrap();
    }

    #[test]
    fn an_existing_mta_is_rejected_without_uninitializing_it() {
        std::thread::spawn(|| {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                .ok()
                .unwrap();
            assert!(SingleThreadedApartment::enter().is_err());
            let mut apartment = APTTYPE_CURRENT;
            let mut qualifier = APTTYPEQUALIFIER_NONE;
            assert!(
                unsafe { CoGetApartmentType(&raw mut apartment, &raw mut qualifier) }
                    .is_ok()
            );
            assert_eq!(apartment, APTTYPE_MTA);
            unsafe { CoUninitialize() };
        })
        .join()
        .unwrap();
    }
}
