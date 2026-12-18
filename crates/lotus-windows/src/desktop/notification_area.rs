//! Desktop-local compatibility endpoint for applications using `Shell_NotifyIcon`.
mod minimize;
mod registry;
mod wire;

use std::cell::RefCell;

use lotus_dock::popup::TrayGesture;
use lotus_ui::geometry::PhysicalUnsignedPoint;
use lotus_ui::icon::RasterIcon;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::StationsAndDesktops::{EnumDesktopWindows, GetThreadDesktop};
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, DefWindowProcW, GWLP_USERDATA, GetWindowLongPtrW,
    GetWindowThreadProcessId, PostMessageW, RegisterClassW, RegisterWindowMessageW,
    SetWindowLongPtrW, WM_CLOSE, WM_COPYDATA, WM_NCCREATE, WM_NCDESTROY, WNDCLASSW,
    WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::w;

use self::registry::Registry;
use self::wire::Request;
use crate::NativeError;
use crate::platform::windows::native_window::{
    NativeWindow, WindowCreation, current_instance,
};
use crate::window::SignedPoint;

pub struct NotificationArea {
    // Release task-list ownership before destroying its receiver.
    minimize: Option<minimize::Lease>,
    window: NativeWindow<RefCell<Registry>>,
}

pub struct Item {
    pub token: u64,
    pub title: String,
    pub artwork: Option<RasterIcon>,
}

impl NotificationArea {
    pub fn create() -> Result<Self, NativeError> {
        let instance = current_instance()?;
        let class = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: Some(receive),
            lpszClassName: w!("Shell_TrayWnd"),
            ..Default::default()
        };
        if unsafe { RegisterClassW(&raw const class) } == 0 {
            return Err(windows::core::Error::from_thread().into());
        }
        let specification = WindowCreation {
            title: "Lotus Notification Area",
            style: WS_POPUP,
            extended_style: WS_EX_TOOLWINDOW,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            owner: None,
        };
        // SAFETY: receive installs this state at creation and clears it on destruction.
        let window = unsafe {
            NativeWindow::create(
                instance,
                class.lpszClassName,
                specification,
                Box::default(),
            )
        }?;
        announce_receiver();
        Ok(Self {
            minimize: minimize::Lease::acquire(window.hwnd()),
            window,
        })
    }

    pub fn sync_buttons(
        &self,
        dock: crate::WindowHandle,
        revision: u64,
        slots: impl FnOnce() -> Vec<(
            lotus_core::window::TrackedWindowKey,
            lotus_dock::scene::PixelRect,
        )>,
    ) {
        if self.minimize.is_some() {
            self.window
                .state()
                .borrow_mut()
                .buttons
                .update(dock, revision, slots);
        }
    }

    pub fn items(&self) -> Vec<Item> {
        self.window.state().borrow_mut().items()
    }

    pub fn activate(
        &self,
        token: u64,
        gesture: TrayGesture,
        popup: crate::WindowHandle,
        origin: PhysicalUnsignedPoint,
    ) {
        self.window
            .state()
            .borrow()
            .activate(token, gesture, popup, origin);
    }

    pub fn dock_anchor(owner: crate::WindowHandle) -> Result<SignedPoint, NativeError> {
        use windows::Win32::UI::HiDpi::GetDpiForWindow;
        use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

        let mut bounds = windows::Win32::Foundation::RECT::default();
        // The triggering dock owns the HWND. Both calls borrow it synchronously.
        let dpi = unsafe {
            GetWindowRect(owner.raw(), &raw mut bounds)?;
            GetDpiForWindow(owner.raw())
        };
        Ok(SignedPoint {
            x: bounds.right,
            y: owner.dock_popup_y(bounds.top, dpi),
        })
    }
}

fn on_current_desktop(owner: HWND) -> bool {
    // A thread in another process may not expose its desktop handle. Look up
    // the root in this desktop's own enumeration instead.
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GA_ROOT, GetAncestor, HWND_MESSAGE,
    };
    use windows::core::PCWSTR;
    struct Lookup {
        root: HWND,
        found: bool,
    }
    unsafe extern "system" fn visit(hwnd: HWND, state: LPARAM) -> windows::core::BOOL {
        // The stack-local lookup lives throughout this synchronous enumeration.
        let lookup = unsafe {
            &mut *std::ptr::with_exposed_provenance_mut::<Lookup>(state.0.cast_unsigned())
        };
        lookup.found = hwnd == lookup.root;
        windows::core::BOOL::from(!lookup.found)
    }
    let mut lookup = Lookup {
        root: unsafe { GetAncestor(owner, GA_ROOT) },
        found: false,
    };
    let Ok(desktop) = (unsafe { GetThreadDesktop(GetCurrentThreadId()) }) else {
        return false;
    };
    let state = LPARAM((&raw mut lookup).addr().cast_signed());
    let _ = unsafe { EnumDesktopWindows(Some(desktop), Some(visit), state) };
    if lookup.found {
        return true;
    }

    // Message-only callback windows are absent from top-level enumeration.
    let mut previous = None;
    while let Ok(window) = unsafe {
        FindWindowExW(Some(HWND_MESSAGE), previous, PCWSTR::null(), PCWSTR::null())
    } {
        if window == owner {
            return true;
        }
        previous = Some(window);
    }
    false
}

// Re-register running apps after a lab restart. Never broadcast to other desktops.
fn announce_receiver() {
    unsafe extern "system" fn announce(hwnd: HWND, message: LPARAM) -> windows::core::BOOL {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut process)) };
        if process != unsafe { GetCurrentProcessId() } {
            let _ = unsafe {
                PostMessageW(
                    Some(hwnd),
                    u32::try_from(message.0).unwrap_or_default(),
                    WPARAM(0),
                    LPARAM(0),
                )
            };
        }
        windows::core::BOOL(1)
    }
    let message = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    if message != 0
        && let Ok(desktop) = unsafe { GetThreadDesktop(GetCurrentThreadId()) }
    {
        let _ = unsafe {
            EnumDesktopWindows(
                Some(desktop),
                Some(announce),
                LPARAM((message as usize).cast_signed()),
            )
        };
    }
}

unsafe extern "system" fn receive(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    // NativeWindow keeps the registry alive through synchronous window destruction.
    match message {
        WM_NCCREATE => {
            let create = unsafe {
                &*std::ptr::with_exposed_provenance::<CREATESTRUCTW>(l.0.cast_unsigned())
            };
            unsafe {
                SetWindowLongPtrW(
                    hwnd,
                    GWLP_USERDATA,
                    create.lpCreateParams.addr().cast_signed(),
                )
            };
        }
        WM_NCDESTROY => {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
        }
        WM_CLOSE => return LRESULT(0),
        message if minimize::Targets::lifecycle(message, w) => {
            if let Some(parent) = super::host::Supervisor::inherited() {
                parent.forward_view_event(w.0, l.0);
            }
            return LRESULT(0);
        }
        message if minimize::Targets::requested(message, w) => {
            let address = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
            let state = std::ptr::with_exposed_provenance::<RefCell<Registry>>(
                address.cast_unsigned(),
            );
            let answered = unsafe { state.as_ref() }
                .and_then(|state| state.try_borrow().ok()?.buttons.reply(l));
            return LRESULT(isize::from(answered.is_some()));
        }
        WM_COPYDATA if l.0 != 0 => {
            let address = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
            let state = std::ptr::with_exposed_provenance::<RefCell<Registry>>(
                address.cast_unsigned(),
            );
            // Windows owns both buffers for the duration of this call only.
            let packet = unsafe {
                &*std::ptr::with_exposed_provenance::<COPYDATASTRUCT>(l.0.cast_unsigned())
            };
            if packet.dwData == 3 {
                let result =
                    unsafe { wire::GeometryQuery::read(w, packet) }.and_then(|query| {
                        unsafe { state.as_ref() }?
                            .try_borrow()
                            .ok()?
                            .geometry(&query)
                    });
                return LRESULT(result.unwrap_or_default());
            }
            let accepted = unsafe { state.as_ref() }
                .and_then(|cell| cell.try_borrow_mut().ok())
                .is_some_and(|mut registry| {
                    unsafe { Request::read(w, packet) }
                        .is_some_and(|request| registry.apply(request))
                });
            return LRESULT(isize::from(accepted));
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}
