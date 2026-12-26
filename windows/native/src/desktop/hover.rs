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
use windows::Win32::Graphics::Gdi::{
    MONITOR_DEFAULTTONULL, MonitorFromWindow, ScreenToClient,
};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, OleInitialize,
    OleUninitialize, RegisterDragDrop, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, KillTimer, SetTimer, WindowFromPoint,
};
use windows::core::{Ref, Result, implement};

use crate::WindowHandle;
use crate::applications::activation::focus_window;

type Slots = Vec<(TrackedWindowKey, PixelRect)>;

pub struct DragHover {
    window: HWND,
    groups: RefCell<Vec<Vec<TrackedWindowKey>>>,
    revision: Cell<Option<u64>>,
    slots: Rc<RefCell<Slots>>,
    pointer: Rc<Cell<Option<POINTL>>>,
}

impl DragHover {
    /// The owning dock must drop this registration before destroying its HWND.
    pub fn register(owner: WindowHandle) -> Option<Self> {
        if !super::host::Supervisor::inherited()?.active_sign_in() {
            return None;
        }
        let window = owner.raw();
        let slots = Rc::new(RefCell::new(Vec::new()));
        let pointer = Rc::new(Cell::new(None));
        let target: IDropTarget = Target {
            pointer: pointer.clone(),
            window,
            slots: slots.clone(),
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
        Some(Self {
            window,
            slots,
            pointer,
            groups: RefCell::default(),
            revision: Cell::new(None),
        })
    }

    pub fn update(
        &self,
        revision: u64,
        resolve: impl FnOnce() -> Vec<Vec<TrackedWindowKey>>,
    ) {
        if self.revision.replace(Some(revision)) == Some(revision) {
            return;
        }
        let groups = resolve();
        if *self.groups.borrow() == groups {
            return;
        }
        let previous = self.groups.replace(groups);
        // MRU changes need no repaint. Keep the last painted bounds only when
        // the exact same windows still belong to the same source indices.
        let groups = self.groups.borrow();
        let mut slots = self.slots.borrow_mut();
        if previous.len() != groups.len()
            || previous.iter().zip(groups.iter()).any(|(old, new)| {
                old.len() != new.len() || old.iter().any(|key| !new.contains(key))
            })
        {
            slots.clear();
            cancel(self.window);
            return;
        }
        for group in groups.iter().filter(|g| g.len() > 1) {
            if let Some(start) = slots.iter().position(|(key, _)| group.contains(key)) {
                for ((key, _), next) in slots[start..].iter_mut().zip(group) {
                    *key = *next;
                }
            }
        }
        drop(slots);
        self.refresh_dwell();
    }

    pub fn present<Asset: Clone>(&self, scene: &lotus_dock::scene::DockScene<Asset>) {
        {
            let groups = self.groups.borrow();
            let mut slots = self.slots.borrow_mut();
            slots.clear();
            scene.painted_buttons(|index, bounds| {
                if let Some(keys) = groups.get(index) {
                    slots.extend(keys.iter().map(|key| (*key, bounds)));
                }
            });
        }
        self.refresh_dwell();
    }

    fn refresh_dwell(&self) {
        // A stationary OLE drag need not receive another DragOver. Re-arm
        // against the actual painted target, never activate inside a paint.
        if let Some(point) = self.pointer.get() {
            Target {
                window: self.window,
                slots: self.slots.clone(),
                pointer: self.pointer.clone(),
            }
            .hover(point, false);
        }
    }
}

impl Drop for DragHover {
    fn drop(&mut self) {
        cancel(self.window);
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
    pointer: Rc<Cell<Option<POINTL>>>,
    window: HWND,
    slots: Rc<RefCell<Slots>>,
}

// Only one external drag can own the pointer on this STA. Keep its timer
// separate from the dock's animation timers and internal pointer capture.
thread_local! {
    static DWELL: RefCell<Option<Dwell>> = const { RefCell::new(None) };
}

const DWELL_MS: u32 = 450;

struct Dwell {
    window: HWND,
    slots: Rc<RefCell<Slots>>,
    key: TrackedWindowKey,
    started: Option<Instant>,
    timer: usize,
}

impl Dwell {
    fn due(&self) -> bool {
        self.started.is_some_and(|start| {
            start.elapsed() >= Duration::from_millis(u64::from(DWELL_MS))
        })
    }

    fn stop_timer(&mut self) {
        if self.timer != 0 {
            let _ = unsafe { KillTimer(None, self.timer) };
            self.timer = 0;
        }
    }
}

impl Drop for Dwell {
    fn drop(&mut self) {
        self.stop_timer();
    }
}

fn cancel(window: HWND) {
    DWELL.with_borrow_mut(|active| {
        if active.as_ref().is_some_and(|dwell| dwell.window == window) {
            *active = None;
        }
    });
}

fn candidate(
    window: HWND,
    slots: &[(TrackedWindowKey, PixelRect)],
    mut point: POINT,
) -> Option<TrackedWindowKey> {
    if !unsafe { ScreenToClient(window, &raw mut point) }.as_bool() {
        return None;
    }
    let x = u32::try_from(point.x).ok()?;
    let y = u32::try_from(point.y).ok()?;
    let start = slots.iter().position(|(_, rect)| rect.contains(x, y))?;
    let (first, bounds) = slots[start];
    let rest = &slots[start + 1..];
    if rest.first().is_none_or(|(_, rect)| *rect != bounds) {
        return Some(first);
    }
    // A group can span displays. Preserve published order within this
    // display, falling back to the group's preferred window elsewhere.
    let display = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONULL) };
    let local = |key: TrackedWindowKey| {
        let Ok(address) = usize::try_from(key.id.get()) else {
            return false;
        };
        let hwnd = HWND(std::ptr::with_exposed_provenance_mut(address));
        unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) == display }
    };
    if display.0.is_null() || local(first) {
        return Some(first);
    }
    Some(
        rest.iter()
            .take_while(|(_, rect)| *rect == bounds)
            .find(|(key, _)| local(*key))
            .map_or(first, |(key, _)| *key),
    )
}

impl Target {
    fn hover(&self, pt: POINTL, allow_activation: bool) {
        self.pointer.set(Some(pt));
        let point = POINT { x: pt.x, y: pt.y };
        let Some(key) = candidate(self.window, &self.slots.borrow(), point) else {
            cancel(self.window);
            return;
        };
        let due = DWELL.with_borrow_mut(|active| {
            if let Some(dwell) = active
                && dwell.window == self.window
                && dwell.key == key
            {
                return dwell.due();
            }
            // DragOver need not repeat while stationary. A thread timer
            // supplies the wake, with DragOver itself as a fallback.
            *active = Some(Dwell {
                window: self.window,
                slots: self.slots.clone(),
                key,
                started: Some(Instant::now()),
                timer: unsafe { SetTimer(None, 0, DWELL_MS, Some(on_timer)) },
            });
            false
        });
        if due && allow_activation {
            activate(self.window, point);
        }
    }
}

unsafe extern "system" fn on_timer(_: HWND, _: u32, id: usize, _: u32) {
    // KillTimer cannot retract queued messages, and IDs can be reused.
    let Some(window) = DWELL.with_borrow(|active| {
        active
            .as_ref()
            .filter(|dwell| dwell.timer == id && dwell.due())
            .map(|dwell| dwell.window)
    }) else {
        return;
    };
    let mut point = POINT::default();
    if unsafe { GetCursorPos(&raw mut point) }.is_ok()
        && unsafe { WindowFromPoint(point) } == window
    {
        activate(window, point);
    } else {
        cancel(window);
    }
}

fn activate(window: HWND, point: POINT) {
    let target = DWELL.with_borrow_mut(|active| {
        let dwell = active.as_mut()?;
        if dwell.window != window || !dwell.due() {
            return None;
        }
        if candidate(window, &dwell.slots.borrow(), point) != Some(dwell.key) {
            *active = None;
            return None;
        }
        dwell.stop_timer();
        dwell.started = None;
        Some(dwell.key)
    });
    // Activation can pump messages. Disarm and release all borrows first.
    if let Some(key) = target {
        let _ = focus_window(key);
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
        cancel(self.window);
        self.hover(*pt, true);
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        decline(effect)?;
        self.hover(*pt, true);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.pointer.set(None);
        cancel(self.window);
        Ok(())
    }

    fn Drop(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.pointer.set(None);
        cancel(self.window);
        decline(effect)
    }
}
