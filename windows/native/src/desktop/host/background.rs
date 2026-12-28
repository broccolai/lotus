mod wallpaper;
use wallpaper::Wallpaper;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT, PaintDesktop,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, DefWindowProcW, GWLP_USERDATA, GetSystemMetrics, GetWindowLongPtrW,
    IDC_ARROW, LoadCursorW, MA_NOACTIVATE, PostMessageW, RegisterClassW,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetTimer,
    SetWindowLongPtrW, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DISPLAYCHANGE, WM_ENDSESSION,
    WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_SETTINGCHANGE,
    WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::Error;

use super::view_process::DesktopView;
use super::{CLASS, RESTART};
use crate::NativeError;
use crate::window::interaction::next_message;
use crate::window::native::{
    Activation, NativeWindow, WindowCreation, WindowLayer, WindowPlacement,
    current_instance,
};

const OPEN_MENU: u32 = WM_APP + 53;
const REPOSITION: u32 = WM_APP + 54;
const RETURN: u32 = WM_APP + 55;
const WALLPAPER_READY: u32 = WM_APP + 61;

#[derive(Clone, Copy)]
pub enum DesktopChange {
    Unchanged,
    Replacing,
    Recovered,
    Lost,
}

pub enum Action {
    Tick,
    FirstFrame(u32),
    Restart,
    RestartSettings(u32),
    Trial(u32),
    Material(bool),
    MaterialReady(u32),
    Return,
    SignOut,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DesktopMode {
    Rehearsal,
    Wallpaper,
    /// Only the independently verified Shell32 browser, with wallpaper recovery.
    BrowserOnly,
    /// Shell32 or the embedded controller must own desktop registration.
    Windows,
}

pub struct DesktopHost {
    view: Option<DesktopView>,
    snap: Option<super::snap::Session>,
    window: NativeWindow<Wallpaper>,
    rehearsal: bool,
}

impl DesktopHost {
    pub fn create(mode: DesktopMode) -> Result<Self, NativeError> {
        Self::create_with_browser(mode, || {})
    }

    /// The browser child has been claimed, but has not yet confirmed ownership.
    /// Only independent preparation may overlap this wait.
    pub fn create_with_browser(
        mode: DesktopMode,
        preparing: impl FnOnce(),
    ) -> Result<Self, NativeError> {
        let instance = current_instance()?;
        let class = WNDCLASSW {
            hInstance: instance,
            lpszClassName: CLASS,
            lpfnWndProc: Some(procedure),
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
            ..Default::default()
        };
        if unsafe { RegisterClassW(&raw const class) } == 0 {
            return Err(Error::from_thread().into());
        }
        let spec = WindowCreation {
            title: "Lotus desktop",
            style: WS_POPUP,
            extended_style: WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            x: 0,
            y: 0,
            width: 1,
            height: 1,
            owner: None,
        };
        // SAFETY: procedure retains only the creation pointer until WM_NCDESTROY.
        let window =
            unsafe { NativeWindow::create(instance, CLASS, spec, Box::default())? };
        let snap = match mode {
            DesktopMode::Windows => super::snap::Session::begin(),
            _ => None,
        };
        let view = match mode {
            DesktopMode::Windows | DesktopMode::BrowserOnly => {
                DesktopView::start(window.hwnd(), mode == DesktopMode::Windows, preparing)
            }
            DesktopMode::Wallpaper | DesktopMode::Rehearsal => None,
        };
        let host = Self {
            snap: snap.filter(|_| view.as_ref().is_some_and(DesktopView::original_ready)),
            view,
            window,
            rehearsal: mode == DesktopMode::Rehearsal,
        };
        if host.view.is_none() {
            host.place()?;
        }
        if host.view.is_none()
            && matches!(mode, DesktopMode::Wallpaper | DesktopMode::BrowserOnly)
        {
            register_desktop(host.window.hwnd());
        }

        if unsafe { SetTimer(Some(host.window.hwnd()), 1, 1000, None) } == 0 {
            return Err(Error::from_thread().into());
        }
        Ok(host)
    }

    pub fn has_desktop_view(&self) -> bool {
        self.view.is_some()
    }

    pub fn original_desktop_ready(&self) -> bool {
        self.view.as_ref().is_some_and(DesktopView::original_ready)
    }

    pub fn stop_desktop_view(&mut self) -> bool {
        self.view.take().is_some_and(|mut view| view.stop())
    }

    fn place(&self) -> Result<(), NativeError> {
        let metric = |which| unsafe { GetSystemMetrics(which) };
        self.window.place_at_layer(
            WindowLayer::Bottom,
            WindowPlacement {
                x: metric(SM_XVIRTUALSCREEN),
                y: metric(SM_YVIRTUALSCREEN),
                width: metric(SM_CXVIRTUALSCREEN),
                height: metric(SM_CYVIRTUALSCREEN),
                activation: Activation::KeepInactive,
                show: true,
            },
        )
    }

    pub fn maintain_desktop(&mut self, dock: u32) -> DesktopChange {
        let change = self
            .view
            .as_mut()
            .map_or(DesktopChange::Unchanged, DesktopView::maintain);
        if matches!(change, DesktopChange::Lost) {
            self.view = None;
            self.snap = None;
            if !super::desktop_present()
                && !super::another_tray(dock)
                && !super::ending_session()
            {
                crate::diagnostics::record_message(
                    "shell.desktop_view",
                    "Returning to recovery wallpaper",
                );
                register_desktop(self.window.hwnd());
                if !super::competing_desktop()
                    && let Err(error) = self.place()
                {
                    crate::diagnostics::record_message("shell.desktop", &error.to_string());
                }
            }
        }
        self.poll_wallpaper();
        change
    }

    fn poll_wallpaper(&self) {
        if self.window.is_visible() && self.window.state().poll() {
            let _ = unsafe { InvalidateRect(Some(self.window.hwnd()), None, false) };
        }
    }

    pub fn next_action(
        &mut self,
    ) -> Result<Action, crate::window::interaction::MessagePumpError> {
        loop {
            let Some(message) = next_message()? else {
                return Ok(Action::SignOut);
            };
            if message.is_thread_message() && message.id() == WALLPAPER_READY {
                self.poll_wallpaper();
                continue;
            }
            if message.target_window() == Some(self.window.handle()) {
                match message.id() {
                    WM_TIMER if message.parameter() == 1 => {
                        return Ok(Action::Tick);
                    }
                    super::FIRST_FRAME if !self.rehearsal => {
                        if let Ok(pid) = u32::try_from(message.parameter()) {
                            return Ok(Action::FirstFrame(pid));
                        }
                    }
                    super::TRIAL if !self.rehearsal => {
                        return Ok(Action::Trial(
                            u32::try_from(message.parameter()).unwrap_or_default(),
                        ));
                    }
                    RESTART => {
                        return Ok(Action::RestartSettings(
                            u32::try_from(message.parameter()).unwrap_or_default(),
                        ));
                    }
                    RETURN => return Ok(Action::Return),
                    super::MATERIAL if !self.rehearsal => {
                        return Ok(Action::Material(message.parameter() == 1));
                    }
                    super::MATERIAL_READY if !self.rehearsal => {
                        return Ok(Action::MaterialReady(
                            u32::try_from(message.parameter()).unwrap_or_default(),
                        ));
                    }
                    super::menu::SELECT => {
                        if let Some(action) = super::menu::action(
                            i32::try_from(message.parameter()).unwrap_or_default(),
                        ) {
                            return Ok(action);
                        }
                        continue;
                    }
                    super::menu::FALLBACK => {
                        if let Some(action) =
                            self.recovery(super::menu::point(message.parameter()))
                        {
                            return Ok(action);
                        }
                        continue;
                    }
                    OPEN_MENU => {
                        let point = super::menu::point(message.parameter());
                        if let Some(action) = self.menu(point) {
                            return Ok(action);
                        }
                        continue;
                    }
                    REPOSITION => {
                        // Only the active wallpaper surface may show itself. A hidden
                        // recovery host still receives display and wallpaper broadcasts.
                        if !self.window.is_visible() {
                            continue;
                        }
                        let _ = self.place();
                        self.window.state().reset();
                        let _ = unsafe {
                            InvalidateRect(Some(self.window.hwnd()), None, false)
                        };
                    }
                    _ => {}
                }
            }
            message.dispatch();
        }
    }

    fn menu(&self, point: (i32, i32)) -> Option<Action> {
        // A broken shell extension must never block desktop recovery.
        if !super::menu::recovery_requested() && super::menu::launch(point, self.rehearsal)
        {
            return None;
        }
        self.recovery(point)
    }

    fn recovery(&self, point: (i32, i32)) -> Option<Action> {
        let choice = super::menu::choose_recovery(point, self.rehearsal)?;
        super::menu::action(choice)
    }
}

// The registration belongs to this HWND and is released when the supervisor
// destroys it. Never clear somebody else's registration during recovery.
fn register_desktop(window: HWND) {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::UI::WindowsAndMessaging::GetShellWindow;
    use windows::core::{BOOL, s, w};
    type Register = unsafe extern "system" fn(HWND) -> BOOL;
    let registered = unsafe {
        GetModuleHandleW(w!("user32.dll"))
            .ok()
            .and_then(|module| GetProcAddress(module, s!("SetShellWindow")))
            .is_some_and(|procedure| {
                let register: Register = std::mem::transmute(procedure);
                GetShellWindow().is_invalid()
                    && register(window).as_bool()
                    && GetShellWindow() == window
            })
    };
    crate::diagnostics::record_diagnostic(
        "shell.desktop",
        if registered {
            "Desktop registration confirmed"
        } else {
            "Desktop registration unavailable"
        },
    );
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    match message {
        WM_NCCREATE => {
            // NativeWindow supplies CREATESTRUCTW during synchronous creation.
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
        WM_MOUSEACTIVATE => {
            return LRESULT(MA_NOACTIVATE.cast_signed() as isize);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(hwnd, &raw mut paint);
                let address = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
                // NativeWindow keeps this pointer valid until WM_NCDESTROY.
                let wallpaper =
                    std::ptr::with_exposed_provenance::<Wallpaper>(address.cast_unsigned())
                        .as_ref();
                if let Some(wallpaper) = wallpaper {
                    wallpaper.paint(dc);
                } else {
                    let _ = PaintDesktop(dc);
                }
                let _ = EndPaint(hwnd, &raw const paint);
            }
            return LRESULT(0);
        }
        WM_CLOSE | WM_CONTEXTMENU => {
            let event = if message == WM_CLOSE {
                RETURN
            } else {
                OPEN_MENU
            };
            let _ = unsafe {
                PostMessageW(Some(hwnd), event, WPARAM(l.0.cast_unsigned()), LPARAM(0))
            };
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            if message == WM_DISPLAYCHANGE
                || w.0
                    == windows::Win32::UI::WindowsAndMessaging::SPI_SETDESKWALLPAPER.0
                        as usize
            {
                let _ =
                    unsafe { PostMessageW(Some(hwnd), REPOSITION, WPARAM(0), LPARAM(0)) };
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
        WM_ENDSESSION if w.0 != 0 => crate::window::interaction::request_exit(0),
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}
