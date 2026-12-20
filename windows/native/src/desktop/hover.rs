//! External OLE drags can reveal a running window. The dock never requests
//! data, accepts a drop, or opens a file on the user's behalf.
#![allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    reason = "windows-core COM implementation macro"
)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use lotus_core::window::TrackedWindowKey;
use lotus_dock::scene::PixelRect;
use windows::Win32::Foundation::{E_POINTER, HWND, POINT, POINTL};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, OleInitialize,
    OleUninitialize, RegisterDragDrop, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::core::{Ref, Result, implement};

use crate::WindowHandle;
use crate::applications::activation::focus_window;

type Slots = Vec<(TrackedWindowKey, PixelRect)>;

pub struct DragHover {
    window: HWND,
    slots: Rc<RefCell<Slots>>,
}

impl DragHover {
    /// The owning dock must drop this registration before destroying its HWND.
    pub fn register(owner: WindowHandle) -> Option<Self> {
        if !super::host::Supervisor::inherited()?.active_sign_in() {
            return None;
        }
        let window = owner.raw();
        let slots = Rc::new(RefCell::new(Vec::new()));
        let target: IDropTarget = Target {
            window,
            slots: slots.clone(),
            dwell: Cell::new(None),
        }
        .into();
        // SAFETY: registration holds the COM reference on this pumping STA.
        // Balance every successful initialization, including S_FALSE.
        unsafe {
            OleInitialize(None).ok()?;
            if RegisterDragDrop(window, &target).is_err() {
                OleUninitialize();
                return None;
            }
        }
        Some(Self { window, slots })
    }

    pub fn update(&self, slots: Slots) {
        self.slots.replace(slots);
    }
}

impl Drop for DragHover {
    fn drop(&mut self) {
        self.slots.borrow_mut().clear();
        // SAFETY: the registration and its HWND belong to this same STA.
        unsafe {
            let _ = RevokeDragDrop(self.window);
            OleUninitialize();
        }
    }
}

#[implement(IDropTarget, Agile = false)]
struct Target {
    window: HWND,
    slots: Rc<RefCell<Slots>>,
    dwell: Cell<Option<(TrackedWindowKey, Option<Instant>)>>,
}

impl Target {
    fn hover(&self, pt: &POINTL) {
        let mut point = POINT { x: pt.x, y: pt.y };
        let candidate = if unsafe { ScreenToClient(self.window, &raw mut point) }.as_bool()
            && let (Ok(x), Ok(y)) = (u32::try_from(point.x), u32::try_from(point.y))
        {
            self.slots
                .borrow()
                .iter()
                .find(|(_, rect)| rect.contains(x, y))
                .map(|(key, _)| *key)
        } else {
            None
        };
        let Some(key) = candidate else {
            self.dwell.set(None);
            return;
        };
        match self.dwell.get() {
            Some((old, start)) if old == key => {
                if start.is_some_and(|time| time.elapsed() >= Duration::from_millis(450)) {
                    self.dwell.set(Some((key, None)));
                    let _ = focus_window(key);
                }
            }
            _ => self.dwell.set(Some((key, Some(Instant::now())))),
        }
    }
}

fn decline(effect: *mut DROPEFFECT) -> Result<()> {
    if effect.is_null() {
        return Err(E_POINTER.into());
    }
    // SAFETY: OLE supplies this writable output for the duration of the call.
    unsafe { effect.write(DROPEFFECT_NONE) };
    Ok(())
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        decline(effect)?;
        self.dwell.set(None);
        self.hover(pt);
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        decline(effect)?;
        self.hover(pt);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.dwell.set(None);
        Ok(())
    }

    fn Drop(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.dwell.set(None);
        decline(effect)
    }
}
