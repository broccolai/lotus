use lotus_dock::popup::TrayGesture;
use lotus_ui::geometry::PhysicalUnsignedPoint;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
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
use crate::native_icon::raster::{OwnedIcon, copy_icon, rasterize_icon};

const NIN_KEYSELECT: u32 = NIN_SELECT + 1;
const MAX_REGISTRATIONS: usize = 256;

#[derive(Default)]
pub(super) struct Registry {
    pub(super) buttons: super::minimize::Targets,
    entries: Vec<Registration>,
    next_token: u64,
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
    anchor: std::cell::Cell<Option<(POINT, u32)>>,
}

impl Registry {
    pub(super) fn items(&mut self) -> Vec<Item> {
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
        origin: PhysicalUnsignedPoint,
    ) {
        if let Some(entry) = self
            .entries
            .iter()
            .find(|item| item.token == token && !item.hidden && item.live())
        {
            let mut point = POINT {
                x: i32::try_from(origin.x).unwrap_or_default(),
                y: i32::try_from(origin.y).unwrap_or_default(),
            };
            if unsafe {
                windows::Win32::Graphics::Gdi::ClientToScreen(popup.raw(), &raw mut point)
            }
            .as_bool()
            {
                // Preserve the drawn icon, not the mouse location. The popup closes
                // before the app can query its geometry on its own message loop.
                let dpi =
                    unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(popup.raw()) };
                let edge = (20 * dpi + 48) / 96;
                entry.anchor.set(Some((point, edge)));
            }
            if matches!(gesture, TrayGesture::Click | TrayGesture::RightClick) {
                let mut cursor = POINT::default();
                if unsafe { GetCursorPos(&raw mut cursor) }.is_ok() {
                    point = cursor;
                }
            }
            entry.invoke(gesture, point);
        }
    }

    pub(super) fn geometry(&self, query: &GeometryQuery) -> Option<isize> {
        let entry = self.entries.iter().find(|entry| {
            if query.guid.is_some() {
                entry.guid == query.guid
            } else {
                entry.guid.is_none() && entry.owner == query.owner && entry.id == query.id
            }
        })?;
        if entry.hidden || !entry.live() {
            return None;
        }
        let (point, edge) = entry.anchor.get()?;
        let packed = if query.extent {
            edge | (edge << 16)
        } else {
            (point.x.cast_unsigned() & 0xffff) | (point.y.cast_unsigned() << 16)
        };
        Some(packed.cast_signed() as isize)
    }

    pub(super) fn apply(&mut self, request: Request) -> bool {
        // Frequent icon changes should not query every other app's window.
        if request.operation == NIM_ADD {
            self.entries.retain(Registration::live);
        }
        let index = self.entries.iter().position(|item| {
            if request.guid.is_some() {
                item.guid == request.guid
            } else {
                item.id == request.id && item.owner == request.owner && item.guid.is_none()
            }
        });
        match (request.operation, index) {
            (NIM_ADD, None)
                if self.entries.len() < MAX_REGISTRATIONS
                    && !request.owner.is_invalid()
                    && on_current_desktop(request.owner) =>
            {
                let mut process = 0;
                let thread = unsafe {
                    GetWindowThreadProcessId(request.owner, Some(&raw mut process))
                };
                if thread == 0 || process == 0 {
                    return false;
                }
                self.next_token += 1;
                let mut item = Registration {
                    token: self.next_token,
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
                    anchor: std::cell::Cell::default(),
                };
                item.update(request);
                self.entries.push(item);
            }
            (operation, Some(index)) => {
                let item = &mut self.entries[index];
                // GUID-based clients can omit hWnd after ADD. Keep the original
                // callback window and reject stale or conflicting identities.
                let guid_only = request.guid.is_some() && request.owner.0.is_null();
                if (!guid_only && item.owner != request.owner) || !item.live() {
                    return false;
                }
                match operation {
                    NIM_MODIFY => item.update(request),
                    NIM_DELETE => {
                        self.entries.remove(index);
                    }
                    NIM_SETFOCUS => {}
                    NIM_SETVERSION if request.version <= NOTIFYICON_VERSION_4 => {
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
    fn live(&self) -> bool {
        let mut process = 0;
        let thread =
            unsafe { GetWindowThreadProcessId(self.owner, Some(&raw mut process)) };
        self.thread == thread && self.process == process
    }

    fn update(&mut self, request: Request) {
        if let Some(icon) = request.icon {
            self.icon = copy_icon(icon);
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

    fn invoke(&self, gesture: TrayGesture, point: POINT) {
        if !(WM_USER..=0xffff).contains(&self.message) {
            return;
        }
        // Tray clients can require foreground activation to display their menus.
        // Only the selected, live owner receives the grant. Still deliver the
        // input if Windows denies it on an inactive desktop.
        let _ = unsafe { AllowSetForegroundWindow(self.process) };
        let send = |event: u32| {
            let (w, l) = if self.version == NOTIFYICON_VERSION_4 {
                (
                    (point.x.cast_unsigned() & 0xffff) | (point.y.cast_unsigned() << 16),
                    (self.id << 16) | event,
                )
            } else {
                (self.id, event)
            };
            // Never run application code synchronously on the Lotus event loop.
            let _ = unsafe {
                PostMessageW(
                    Some(self.owner),
                    self.message,
                    WPARAM(w as usize),
                    LPARAM((l as usize).cast_signed()),
                )
            };
        };
        match gesture {
            TrayGesture::Select if self.version >= NOTIFYICON_VERSION => {
                send(NIN_KEYSELECT);
            }
            TrayGesture::ShortcutMenu if self.version >= NOTIFYICON_VERSION => {
                send(WM_CONTEXTMENU);
            }
            TrayGesture::RightClick | TrayGesture::ShortcutMenu => {
                send(WM_RBUTTONDOWN);
                send(WM_RBUTTONUP);
                if self.version >= NOTIFYICON_VERSION {
                    send(WM_CONTEXTMENU);
                }
            }
            TrayGesture::Click | TrayGesture::Select => {
                send(WM_LBUTTONDOWN);
                send(WM_LBUTTONUP);
                if self.version >= NOTIFYICON_VERSION {
                    send(NIN_SELECT);
                }
            }
        }
    }
}
