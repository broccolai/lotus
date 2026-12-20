use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

use lotus_dock::popup::TrayGesture;
use lotus_ui::geometry::PhysicalRect;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Shell::{
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETFOCUS, NIM_SETVERSION, NIN_SELECT,
    NOTIFYICON_VERSION, NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, GetCursorPos, GetWindowThreadProcessId, PostMessageW,
    WM_CONTEXTMENU, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_USER,
};

use super::wire::{GeometryQuery, Request};
use super::{Item, on_current_desktop};
use crate::assets::native_icon::raster::{OwnedIcon, copy_icon, rasterize_icon};

const NIN_KEYSELECT: u32 = NIN_SELECT + 1;
const MAX_REGISTRATIONS: usize = 256;

// Popup actions can outlive a receiver. Never reuse its row tokens when a
// replacement receiver starts in the same process.
fn next_token() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Default)]
pub(super) struct Registry {
    entries: Vec<Registration>,
    anchor: Cell<Option<Anchor>>,
}

#[derive(Clone, Copy)]
struct Anchor {
    token: u64,
    origin: POINT,
    extent: u32,
}

impl Anchor {
    fn from_popup(token: u64, popup: HWND, bounds: PhysicalRect) -> Option<Self> {
        let mut point = POINT {
            x: i32::try_from(bounds.min_x()).ok()?,
            y: i32::try_from(bounds.min_y()).ok()?,
        };
        if !unsafe { ClientToScreen(popup, &raw mut point) }.as_bool() {
            return None;
        }
        let width = u16::try_from(bounds.width()).ok()?;
        let height = u16::try_from(bounds.height()).ok()?;
        Some(Self {
            token,
            origin: point,
            extent: u32::from(width) | (u32::from(height) << 16),
        })
    }
}

fn pack_point(point: POINT) -> u32 {
    (point.x.cast_unsigned() & 0xffff) | (point.y.cast_unsigned() << 16)
}

struct Registration {
    token: u64,
    owner: HWND,
    thread: u32,
    process: u32,
    id: u32,
    guid: Option<[u8; 16]>,
    message: u32,
    version: u32,
    hidden: bool,
    title: String,
    icon: Option<OwnedIcon>,
}

impl Registry {
    pub(super) fn invalidate_geometry(&self) {
        self.anchor.set(None);
    }

    pub(super) fn items(&mut self) -> Vec<Item> {
        // A new popup can have a different owner, monitor, grid or scroll offset.
        self.invalidate_geometry();
        self.entries.retain(Registration::live);
        self.entries
            .iter()
            .filter(|entry| !entry.hidden)
            .map(|entry| Item {
                token: entry.token,
                title: entry.title.clone(),
                artwork: entry
                    .icon
                    .as_ref()
                    .and_then(|icon| rasterize_icon(icon.get(), "tray", 32).ok()),
            })
            .collect()
    }

    pub(super) fn activate(
        &self,
        token: u64,
        gesture: TrayGesture,
        popup: crate::WindowHandle,
        bounds: PhysicalRect,
    ) -> Result<(), crate::NativeError> {
        let Some(entry) = self
            .entries
            .iter()
            .find(|item| item.token == token && !item.hidden && item.live())
        else {
            return Ok(());
        };
        // The popup closes before the client can query its rectangle. Keep the
        // actual drawn origin separate from the pointer used for mouse events.
        let anchor = Anchor::from_popup(token, popup.raw(), bounds);
        self.anchor.set(anchor);
        let point = match gesture {
            TrayGesture::Click | TrayGesture::RightClick => {
                let mut cursor = POINT::default();
                unsafe { GetCursorPos(&raw mut cursor) }
                    .ok()
                    .map(|()| cursor)
            }
            TrayGesture::Select | TrayGesture::ShortcutMenu => None,
        }
        .or_else(|| anchor.map(|icon| icon.origin));
        // A failed conversion must never pass client coordinates as screen pixels.
        if point.is_none() && entry.version == NOTIFYICON_VERSION_4 {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_FAIL,
                "Could not locate the notification icon on screen.",
            )
            .into());
        }
        entry.invoke(gesture, point.unwrap_or_default())
    }

    pub(super) fn geometry(&self, query: &GeometryQuery) -> Option<isize> {
        let anchor = self.anchor.get()?;
        let entry = self
            .entries
            .iter()
            .find(|item| item.token == anchor.token)?;
        // NOTIFYICONIDENTIFIER ignores both hWnd and uID for a non-null GUID.
        // Still validate the original callback window before returning a rect.
        if entry.hidden
            || !entry.matches(query.owner, query.id, query.guid)
            || !entry.live()
        {
            return None;
        }
        let packed = if query.extent {
            anchor.extent
        } else {
            pack_point(anchor.origin)
        };
        Some(packed.cast_signed() as isize)
    }

    pub(super) fn apply(&mut self, request: Request) -> bool {
        // Frequent icon changes should not query every other app's window.
        if request.operation == NIM_ADD {
            self.entries.retain(Registration::live);
        }
        let index = self
            .entries
            .iter()
            .position(|item| item.matches(request.owner, request.id, request.guid));
        match (request.operation, index) {
            (NIM_ADD, None)
                if self.entries.len() < MAX_REGISTRATIONS
                    && !request.owner.is_invalid() =>
            {
                let mut process = 0;
                let thread = unsafe {
                    GetWindowThreadProcessId(request.owner, Some(&raw mut process))
                };
                if thread == 0 || process == 0 || !on_current_desktop(request.owner) {
                    return false;
                }
                let mut item = Registration {
                    token: next_token(),
                    owner: request.owner,
                    thread,
                    process,
                    id: request.id,
                    guid: request.guid,
                    message: 0,
                    version: 0,
                    hidden: false,
                    title: String::new(),
                    icon: None,
                };
                item.update(request);
                // The HWND can disappear or be reused during desktop enumeration.
                if !item.live() {
                    return false;
                }
                self.entries.push(item);
            }
            (operation, Some(index)) => {
                let item = &mut self.entries[index];
                if !item.accepts(request.owner) {
                    return false;
                }
                match operation {
                    NIM_MODIFY => {
                        let previous = (item.hidden, item.message);
                        item.update(request);
                        // Never route a row from an open snapshot to a replacement
                        // callback or resurrect it after a hide/show cycle.
                        if previous != (item.hidden, item.message) {
                            item.token = next_token();
                        }
                    }
                    NIM_DELETE => {
                        self.entries.remove(index);
                    }
                    NIM_SETFOCUS => {}
                    NIM_SETVERSION
                        if matches!(
                            request.version,
                            0 | NOTIFYICON_VERSION | NOTIFYICON_VERSION_4
                        ) =>
                    {
                        item.version = request.version;
                    }
                    _ => return false,
                }
            }
            _ => return false,
        }
        true
    }
}

impl Registration {
    fn matches(&self, owner: HWND, id: u32, guid: Option<[u8; 16]>) -> bool {
        self.guid == guid && (guid.is_some() || (self.owner == owner && self.id == id))
    }

    // A GUID can stand alone after ADD. A supplied window must never change
    // which application owns the registration.
    fn accepts(&self, owner: HWND) -> bool {
        (self.owner == owner || (self.guid.is_some() && owner.0.is_null())) && self.live()
    }

    fn live(&self) -> bool {
        let mut process = 0;
        let thread =
            unsafe { GetWindowThreadProcessId(self.owner, Some(&raw mut process)) };
        self.thread == thread && self.process == process
    }

    fn update(&mut self, request: Request) {
        if let Some(icon) = request.icon {
            if icon.0.is_null() {
                self.icon = None;
            } else if let Some(copy) = copy_icon(icon) {
                self.icon = Some(copy);
            }
        }
        if let Some(title) = request.title {
            self.title = title;
        }
        if let Some(hidden) = request.hidden {
            self.hidden = hidden;
        }
        if let Some(message) = request.message {
            self.message = message;
        }
    }

    fn invoke(&self, gesture: TrayGesture, point: POINT) -> Result<(), crate::NativeError> {
        if !(WM_USER..=0xffff).contains(&self.message) {
            return Ok(());
        }
        // Tray clients can require foreground activation to display their menus.
        // Only the selected, live owner receives the grant. Still deliver the
        // input if Windows denies it on an inactive desktop.
        let _ = unsafe { AllowSetForegroundWindow(self.process) };
        let events: &[u32] = match (gesture, self.version >= NOTIFYICON_VERSION) {
            (TrayGesture::Select, true) => &[NIN_KEYSELECT],
            (TrayGesture::ShortcutMenu, true) => &[WM_CONTEXTMENU],
            (TrayGesture::Click, true) => &[WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT],
            (TrayGesture::RightClick, true) => {
                &[WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU]
            }
            (TrayGesture::Click, false) => &[WM_LBUTTONDOWN, WM_LBUTTONUP],
            // Pre-version-3 clients receive the right-button pair for either
            // keyboard gesture, as well as for an actual right click.
            (_, false) => &[WM_RBUTTONDOWN, WM_RBUTTONUP],
        };
        for &event in events {
            // A client can destroy its callback window on the first button event.
            if !self.live() {
                break;
            }
            let (w, l) = if self.version == NOTIFYICON_VERSION_4 {
                (pack_point(point), (self.id << 16) | event)
            } else {
                (self.id, event)
            };
            // Never run application code synchronously on the Lotus event loop.
            unsafe {
                PostMessageW(
                    Some(self.owner),
                    self.message,
                    WPARAM(w as usize),
                    LPARAM((l as usize).cast_signed()),
                )?;
            }
        }
        Ok(())
    }
}
