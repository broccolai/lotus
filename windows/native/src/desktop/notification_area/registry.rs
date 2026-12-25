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
    AllowSetForegroundWindow, GetWindowThreadProcessId, PostMessageW, WM_CONTEXTMENU,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_USER,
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
    width: u16,
    height: u16,
}

impl Anchor {
    // SystemTray's IconView::OnKeyboardInvoked targets the center of the
    // drawn icon. Shell_NotifyIconGetRect still needs its top-left corner.
    fn center(self) -> POINT {
        POINT {
            x: self.origin.x.saturating_add(i32::from(self.width / 2)),
            y: self.origin.y.saturating_add(i32::from(self.height / 2)),
        }
    }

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
            width,
            height,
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
    revealed: bool,
    title: String,
    icon: Option<OwnedIcon>,
}

impl Registry {
    pub(super) fn invalidate_geometry(&self) {
        self.anchor.set(None);
    }

    pub(super) fn items(&mut self, reveal: bool) -> Vec<Item> {
        // A new popup can have a different owner, monitor, grid or scroll offset.
        self.invalidate_geometry();
        self.entries.retain(Registration::live);
        // A hidden registration can be a temporary placeholder. Only expose
        // actionable entries on explicit request, scoped to this popup.
        for entry in &mut self.entries {
            if entry.revealed || (reveal && entry.hidden) {
                entry.token = next_token();
                entry.revealed =
                    reveal && entry.hidden && (WM_USER..=0xffff).contains(&entry.message);
            }
        }
        self.entries
            .iter()
            .filter(|entry| entry.in_popup())
            .map(|entry| {
                let artwork = entry
                    .icon
                    .as_ref()
                    .and_then(|icon| rasterize_icon(icon.get(), "tray", 32).ok());
                let missing =
                    entry.revealed && (artwork.is_none() || entry.title.is_empty());
                Item {
                    token: entry.token,
                    title: if entry.revealed && !entry.title.is_empty() {
                        format!("{} (hidden)", entry.title)
                    } else {
                        entry.title.clone()
                    },
                    artwork,
                    fallback_owner: missing.then_some(entry.process),
                }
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
            .find(|item| item.token == token && item.in_popup() && item.live())
        else {
            return Ok(());
        };
        // The popup closes before the client can query its rectangle. Keep the
        // actual drawn origin separate from the pointer used for mouse events.
        let anchor = Anchor::from_popup(token, popup.raw(), bounds);
        self.anchor.set(anchor);
        let point = match gesture {
            TrayGesture::Click { screen_x, screen_y }
            | TrayGesture::RightClick { screen_x, screen_y } => Some(POINT {
                x: screen_x,
                y: screen_y,
            }),
            TrayGesture::Select | TrayGesture::ShortcutMenu => anchor.map(Anchor::center),
        };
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
        if !entry.in_popup()
            || !entry.matches(query.owner, query.id, query.guid)
            || !entry.live()
        {
            return None;
        }
        let packed = if query.extent {
            u32::from(anchor.width) | (u32::from(anchor.height) << 16)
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
                    revealed: false,
                    title: String::new(),
                    icon: None,
                };
                if !item.update(request) {
                    return false;
                }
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
                        if !item.update(request) {
                            return false;
                        }
                        // Never route a row from an open snapshot to a replacement
                        // callback or resurrect it after a hide/show cycle.
                        if previous != (item.hidden, item.message) {
                            item.revealed = false;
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
    fn in_popup(&self) -> bool {
        !self.hidden || self.revealed
    }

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

    fn update(&mut self, request: Request) -> bool {
        // Copy before committing any fields. A null handle explicitly clears artwork.
        if let Some(icon) = request.icon {
            if icon.0.is_null() {
                self.icon = None;
            } else {
                let Some(copy) = copy_icon(icon) else {
                    return false;
                };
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
        true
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
            (TrayGesture::Click { .. }, true) => {
                &[WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT]
            }
            (TrayGesture::RightClick { .. }, true) => {
                &[WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU]
            }
            // Windows 11 routes primary and secondary invocations separately
            // even when the client never negotiated a notification version.
            (TrayGesture::Click { .. } | TrayGesture::Select, false) => {
                &[WM_LBUTTONDOWN, WM_LBUTTONUP]
            }
            (TrayGesture::RightClick { .. } | TrayGesture::ShortcutMenu, false) => {
                &[WM_RBUTTONDOWN, WM_RBUTTONUP]
            }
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

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
    };
    use windows::core::w;

    use super::*;

    #[test]
    fn hidden_guid_icon_requires_an_explicit_fresh_popup() {
        // SAFETY: This thread owns the message-only test window until destruction.
        let owner = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                None,
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .unwrap()
        };
        let request = |operation, hidden, message| Request {
            operation,
            owner,
            id: 0,
            guid: Some([1; 16]),
            message,
            icon: None,
            title: Some("App".into()),
            hidden,
            version: NOTIFYICON_VERSION_4,
        };
        let mut tray = Registry::default();
        assert!(tray.apply(request(NIM_ADD, Some(true), Some(WM_USER + 1))));
        assert!(tray.apply(request(NIM_SETVERSION, Some(true), None)));
        assert!(tray.apply(request(NIM_MODIFY, Some(true), None)));
        assert!(tray.items(false).is_empty());
        let shown = tray.items(true);
        assert_eq!(shown[0].title, "App (hidden)");
        assert_eq!(shown[0].fallback_owner, Some(std::process::id()));
        assert!(shown[0].artwork.is_none());
        assert!(tray.items(false).is_empty());
        assert_ne!(tray.items(true)[0].token, shown[0].token);
        assert!(tray.apply(request(NIM_MODIFY, None, Some(0))));
        assert!(tray.items(true).is_empty());
        assert!(tray.apply(request(NIM_MODIFY, Some(false), Some(WM_USER + 1))));
        let visible = tray.items(false);
        assert_eq!(visible[0].title, "App");
        assert_eq!(visible[0].fallback_owner, None);
        // SAFETY: No callback was posted. The registry must prune the dead owner.
        unsafe { DestroyWindow(owner).unwrap() };
        assert!(tray.items(true).is_empty());
    }
}
