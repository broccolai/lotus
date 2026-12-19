//! Desktop-local compatibility endpoint for applications using `Shell_NotifyIcon`.
mod minimize;
mod registry;
mod taskbar;
mod wire;

use std::cell::{Cell, RefCell};

use lotus_dock::popup::TrayGesture;
use lotus_ui::geometry::PhysicalUnsignedPoint;
use lotus_ui::icon::RasterIcon;
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::StationsAndDesktops::{EnumDesktopWindows, GetThreadDesktop};
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, DefWindowProcW, GWLP_USERDATA, GetPropW, GetWindowLongPtrW,
    GetWindowThreadProcessId, PostMessageW, RegisterClassW, RegisterWindowMessageW,
    RemovePropW, SPI_SETLOGICALDPIOVERRIDE, SPI_SETWORKAREA, SetPropW, SetWindowLongPtrW,
    UnregisterClassW, WM_APP, WM_CLOSE, WM_COPYDATA, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_NCCREATE, WM_NCDESTROY, WM_SETTINGCHANGE, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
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
    // Drop in order: task-list ownership, receiver HWND, then its window class.
    _minimize: Option<minimize::Lease>,
    window: NativeWindow<Receiver>,
    _class: ReceiverClass,
}

struct ReceiverClass(HINSTANCE);

impl Drop for ReceiverClass {
    fn drop(&mut self) {
        let _ = unsafe { UnregisterClassW(w!("Shell_TrayWnd"), Some(self.0)) };
    }
}

const ANNOUNCE: u32 = WM_APP + 1;

// Shell32 checks the tray's monitor before painting the desktop. The receiver
// itself is a zero-size window, so use the dock's actual display.
fn publish_monitor(receiver: HWND, dock: HWND) {
    let key = w!("TaskbarMonitor");
    // The property borrows a system monitor handle until the next layout.
    unsafe {
        let monitor = HANDLE(MonitorFromWindow(dock, MONITOR_DEFAULTTOPRIMARY).0);
        if !monitor.is_invalid() && GetPropW(receiver, key) != monitor {
            let _ = SetPropW(receiver, key, Some(monitor));
        }
    }
}

#[derive(Default)]
struct Receiver {
    announced: Cell<bool>,
    run_registered: Cell<bool>,
    registry: RefCell<Registry>,
    buttons: RefCell<minimize::Targets>,
    tasks: RefCell<taskbar::Buttons>,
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
        let registered = ReceiverClass(instance);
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
        let window: NativeWindow<Receiver> = unsafe {
            NativeWindow::create(
                instance,
                class.lpszClassName,
                specification,
                Box::default(),
            )
        }?;
        if super::host::Supervisor::inherited().is_some_and(|host| host.active_sign_in()) {
            window
                .state()
                .run_registered
                .set(super::run::register(window.hwnd()));
        }
        // Clients can synchronously re-add icons from TaskbarCreated. Wait for
        // the message pump instead of making them wait on dock initialization.
        unsafe { PostMessageW(Some(window.hwnd()), ANNOUNCE, WPARAM(0), LPARAM(0)) }?;
        Ok(Self {
            _minimize: minimize::Lease::acquire(window.hwnd()),
            window,
            _class: registered,
        })
    }

    pub fn sync_buttons(
        &self,
        dock: crate::WindowHandle,
        revision: u64,
        windows: impl Iterator<Item = lotus_core::window::TrackedWindowKey>,
        slots: impl FnOnce() -> Vec<(
            lotus_core::window::TrackedWindowKey,
            lotus_dock::scene::PixelRect,
        )>,
    ) {
        publish_monitor(self.window.hwnd(), dock.raw());
        let state = self.window.state();
        let mut targets = state.buttons.borrow_mut();
        if targets.update(dock, revision, slots) {
            state.tasks.borrow_mut().sync(self.window.hwnd(), windows);
        }
    }

    pub fn take_activity(
        &self,
    ) -> Option<
        std::collections::HashMap<
            lotus_core::window::TrackedWindowKey,
            lotus_dock::activity::Activity,
        >,
    > {
        self.window.state().tasks.borrow_mut().take_changes()
    }

    pub fn items(&self) -> Vec<Item> {
        self.window.state().registry.borrow_mut().items()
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
            .registry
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

// Re-register running apps after a dock restart. Stay on this desktop.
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
    // NativeWindow keeps the receiver alive through synchronous window destruction.
    let receiver = || {
        let address = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
        let state = std::ptr::with_exposed_provenance::<Receiver>(address.cast_unsigned());
        unsafe { state.as_ref() }
    };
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
        windows::Win32::UI::WindowsAndMessaging::WM_HOTKEY
            if w.0 == super::run::HOTKEY as usize
                && receiver().is_some_and(|state| state.run_registered.get()) =>
        {
            super::run::show_run_dialog();
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            if receiver().is_some_and(|state| state.run_registered.replace(false)) {
                super::run::unregister(hwnd);
            }
            let _ = unsafe { RemovePropW(hwnd, w!("TaskbandHWND")) };
            let _ = unsafe { RemovePropW(hwnd, w!("TaskbarMonitor")) };
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
        }
        WM_CLOSE => return LRESULT(0),
        ANNOUNCE => {
            // This is a public HWND. A repeated post must never trigger another
            // desktop-wide request for registrations.
            if receiver().is_some_and(|state| !state.announced.replace(true)) {
                announce_receiver();
            }
            return LRESULT(0);
        }
        WM_SETTINGCHANGE
            if w.0 != SPI_SETWORKAREA.0 as usize
                && w.0 != SPI_SETLOGICALDPIOVERRIDE.0 as usize =>
        {
            if let Some(mut tasks) =
                receiver().and_then(|state| state.tasks.try_borrow_mut().ok())
            {
                tasks.preferences(hwnd);
            }
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
            if let Some(registry) =
                receiver().and_then(|state| state.registry.try_borrow().ok())
            {
                registry.invalidate_geometry();
            }
        }
        message if minimize::Targets::lifecycle(message, w) => {
            if let Some(parent) = super::host::Supervisor::inherited() {
                parent.forward_view_event(w.0, l.0);
            }
            return LRESULT(0);
        }
        message if minimize::Targets::requested(message, w) => {
            let answered =
                receiver().and_then(|state| state.buttons.try_borrow().ok()?.reply(l));
            return LRESULT(isize::from(answered.is_some()));
        }
        WM_COPYDATA if l.0 != 0 => {
            let Some(state) = receiver() else {
                return LRESULT(0);
            };
            // Windows owns both buffers for the duration of this call only.
            let packet = unsafe {
                &*std::ptr::with_exposed_provenance::<COPYDATASTRUCT>(l.0.cast_unsigned())
            };
            if packet.dwData == 3 {
                let result = unsafe { wire::GeometryQuery::read(w, packet) }
                    .and_then(|query| state.registry.try_borrow().ok()?.geometry(&query));
                return LRESULT(result.unwrap_or_default());
            }
            let accepted = state.registry.try_borrow_mut().is_ok_and(|mut registry| {
                unsafe { Request::read(w, packet) }
                    .is_some_and(|request| registry.apply(request))
            });
            return LRESULT(isize::from(accepted));
        }
        _ => {
            if let Some(mut tasks) =
                receiver().and_then(|state| state.tasks.try_borrow_mut().ok())
            {
                tasks.receive(hwnd, message, w, l);
            }
        }
    }
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}
