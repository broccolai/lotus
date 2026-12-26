//! Desktop-local compatibility endpoint for applications using `Shell_NotifyIcon`.
mod minimize;
mod readiness;
mod registry;
mod taskbar;
pub mod volume;
mod wire;

use std::cell::{Cell, RefCell};
use std::num::NonZeroU32;

use lotus_dock::popup::TrayGesture;
use lotus_ui::geometry::PhysicalRect;
use lotus_ui::icon::RasterIcon;
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, DefWindowProcW, GWLP_USERDATA, GetPropW, GetWindowLongPtrW,
    RegisterClassW, RegisterWindowMessageW, RemovePropW, SPI_SETLOGICALDPIOVERRIDE,
    SPI_SETWORKAREA, SetPropW, SetWindowLongPtrW, UnregisterClassW, WM_CLOSE, WM_COPYDATA,
    WM_DISPLAYCHANGE, WM_DPICHANGED, WM_NCCREATE, WM_NCDESTROY, WM_SETTINGCHANGE,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::w;

use self::registry::Registry;
use self::wire::Request;
use crate::NativeError;
use crate::assets::native_icon::NativeIconCache;
use crate::window::SignedPoint;
use crate::window::native::{NativeWindow, WindowCreation, current_instance};

pub struct NotificationArea {
    // Withdraw readiness before releasing the task list, HWND and class.
    registration: readiness::Registration,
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

// Shell32 checks the tray's monitor before painting the desktop. The receiver
// itself is a zero-size window, so use the dock's actual display.
fn publish_monitor(receiver: HWND, dock: HWND) {
    let key = w!("TaskbarMonitor");
    // The property borrows a system monitor handle until the next layout.
    unsafe {
        let monitor = HANDLE(MonitorFromWindow(dock, MONITOR_DEFAULTTOPRIMARY).0);
        if !monitor.is_invalid()
            && GetPropW(receiver, key) != monitor
            && SetPropW(receiver, key, Some(monitor)).is_ok()
        {
            super::host::dock_monitor_changed();
        }
    }
}

#[derive(Default)]
struct Receiver {
    volume: volume::Commands,
    view_events: Option<(super::host::Supervisor, NonZeroU32)>,
    run_registered: Cell<bool>,
    registry: RefCell<Registry>,
    buttons: RefCell<minimize::Targets>,
    tasks: RefCell<taskbar::Buttons>,
}

pub struct Item {
    pub token: u64,
    pub title: String,
    pub artwork: Option<RasterIcon>,
    fallback_owner: Option<u32>,
}

impl Item {
    fn fill_missing_identity(
        &mut self,
        path: &std::path::Path,
        icons: &mut NativeIconCache,
    ) {
        use std::path::{Component, Prefix};

        if self.title.is_empty()
            && let Some(name) = path.file_stem()
        {
            self.title = format!("{} (hidden)", name.to_string_lossy());
        }
        if self.artwork.is_none()
            && path.is_absolute()
            && matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            self.artwork = icons.icon(path, 32).ok().flatten();
        }
    }
}

impl NotificationArea {
    pub fn volume_request(
        &self,
        action: Option<lotus_dock::popup::VolumeAction>,
    ) -> volume::Reply {
        self.window.state().volume.request(action)
    }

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
        let parent = super::host::Supervisor::inherited();
        let view_events = parent.and_then(|host| {
            let message = unsafe { RegisterWindowMessageW(w!("Lotus.Lab.ViewEvent")) };
            Some((host, NonZeroU32::new(message)?))
        });
        // SAFETY: receive installs this state at creation and clears it on destruction.
        let window: NativeWindow<Receiver> = unsafe {
            NativeWindow::create(
                instance,
                class.lpszClassName,
                specification,
                Box::new(Receiver {
                    view_events,
                    ..Receiver::default()
                }),
            )
        }?;
        window.state().tasks.borrow_mut().preferences(window.hwnd());
        if super::host::Supervisor::inherited().is_some_and(|host| host.active_sign_in()) {
            window
                .state()
                .run_registered
                .set(super::run::register(window.hwnd()));
        }
        Ok(Self {
            registration: readiness::Registration::default(),
            _minimize: minimize::Lease::acquire(window.hwnd()),
            window,
            _class: registered,
        })
    }

    pub fn sync_buttons<'a>(
        &self,
        dock: crate::WindowHandle,
        revision: u64,
        windows: impl Iterator<Item = &'a lotus_core::window::WindowInfo>,
        slots: impl FnOnce() -> Vec<(
            lotus_core::window::TrackedWindowKey,
            lotus_dock::scene::PixelRect,
        )>,
    ) {
        let tray = self.window.hwnd();
        publish_monitor(tray, dock.raw());
        let state = self.window.state();
        let changed = state.buttons.borrow_mut().update(dock, revision, slots);
        let sync = changed || state.tasks.borrow().needs_sync();
        if let Some(message) = self.registration.synchronize(tray, sync) {
            state.tasks.borrow_mut().sync(tray, message, windows);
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

    pub fn items(&self, reveal: bool) -> Vec<Item> {
        let mut items = self.window.state().registry.borrow_mut().items(reveal);
        // Shell icon extraction can pump messages. Release the registry borrow
        // first, and use only the process that owns the callback window.
        let mut icons = None;
        for item in &mut items {
            let Some(pid) = item.fallback_owner.take() else {
                continue;
            };
            if let Some(path) = crate::applications::window_tracker::process_image_path(pid)
            {
                item.fill_missing_identity(
                    &path,
                    icons.get_or_insert_with(NativeIconCache::default),
                );
            }
            if item.title.is_empty() {
                item.title = "Hidden background app".into();
            }
        }
        items
    }

    pub fn activate(
        &self,
        token: u64,
        gesture: TrayGesture,
        popup: crate::WindowHandle,
        bounds: PhysicalRect,
    ) -> Result<(), NativeError> {
        self.window
            .state()
            .registry
            .borrow()
            .activate(token, gesture, popup, bounds)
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
    use windows::Win32::System::StationsAndDesktops::{
        EnumDesktopWindows, GetThreadDesktop,
    };
    use windows::Win32::System::Threading::GetCurrentThreadId;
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
        message if minimize::Targets::app_command(message, w) => {
            let handled = receiver().is_some_and(|state| state.volume.submit(l));
            return LRESULT(isize::from(handled));
        }
        message if minimize::Targets::membership(message, w) => {
            taskbar::membership(receiver(), hwnd, w, l);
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
    // Like Taskband, finish local membership and attention handling before
    // forwarding the original hook once, even if the button state was busy.
    if minimize::Targets::lifecycle(message, w) {
        if let Some((parent, id)) = receiver().and_then(|state| state.view_events.as_ref())
        {
            parent.forward_view_event(*id, w.0, l.0);
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}
