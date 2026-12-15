use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT, PaintDesktop,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CREATESTRUCTW, CreatePopupMenu, DefWindowProcW, DestroyMenu,
    GWLP_USERDATA, GetSystemMetrics, IDC_ARROW, LoadCursorW, MA_NOACTIVATE, MF_SEPARATOR,
    MF_STRING, PostMessageW, RegisterClassW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetTimer, SetWindowLongPtrW, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DISPLAYCHANGE,
    WM_ENDSESSION, WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCCREATE, WM_NCDESTROY, WM_PAINT,
    WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{Error, w};

use super::{CLASS, RESTART};
use crate::NativeError;
use crate::interaction::next_message;
use crate::platform::windows::native_window::{
    Activation, NativeWindow, WindowCreation, WindowLayer, WindowPlacement,
    current_instance,
};

const OPEN_MENU: u32 = WM_APP + 53;
const REPOSITION: u32 = WM_APP + 54;
const RETURN: u32 = WM_APP + 55;

pub enum Action {
    Tick,
    Files,
    TaskManager,
    Restart,
    RestartSettings(u32),
    Return,
    SignOut,
}

pub struct DesktopHost {
    window: NativeWindow<()>,
    rehearsal: bool,
}

impl DesktopHost {
    pub fn create(rehearsal: bool) -> Result<Self, NativeError> {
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
        let window = unsafe { NativeWindow::create(instance, CLASS, spec, Box::new(()))? };
        let host = Self { window, rehearsal };
        host.place()?;
        if unsafe { SetTimer(Some(host.window.hwnd()), 1, 1000, None) } == 0 {
            return Err(Error::from_thread().into());
        }
        Ok(host)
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

    pub fn next_action(&self) -> Result<Action, crate::interaction::MessagePumpError> {
        loop {
            let Some(message) = next_message()? else {
                return Ok(Action::SignOut);
            };
            if message.target_window() == Some(self.window.handle()) {
                match message.id() {
                    WM_TIMER if message.parameter() == 1 => return Ok(Action::Tick),
                    RESTART => {
                        return Ok(Action::RestartSettings(
                            u32::try_from(message.parameter()).unwrap_or_default(),
                        ));
                    }
                    RETURN => return Ok(Action::Return),
                    OPEN_MENU => {
                        let bytes = message.parameter().to_le_bytes();
                        let point = (
                            i32::from(i16::from_le_bytes([bytes[0], bytes[1]])),
                            i32::from(i16::from_le_bytes([bytes[2], bytes[3]])),
                        );
                        if let Some(action) = self.menu(point) {
                            return Ok(action);
                        }
                        continue;
                    }
                    REPOSITION => {
                        let _ = self.place();
                    }
                    _ => {}
                }
            }
            message.dispatch();
        }
    }

    fn menu(&self, point: (i32, i32)) -> Option<Action> {
        let exit = if self.rehearsal {
            w!("End rehearsal")
        } else {
            w!("Return to Windows")
        };
        // This short-lived native menu must be usable even if the GPU or dock failed.
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            let _ = AppendMenuW(menu, MF_STRING, 1, w!("Open Files"));
            let _ = AppendMenuW(menu, MF_STRING, 2, w!("Task Manager"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING, 3, w!("Restart Lotus"));
            let _ = AppendMenuW(menu, MF_STRING, 4, exit);
            let choice = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                point.0,
                point.1,
                None,
                self.window.hwnd(),
                None,
            );
            let _ = DestroyMenu(menu);
            match choice.0 {
                1 => Some(Action::Files),
                2 => Some(Action::TaskManager),
                3 => Some(Action::Restart),
                4 => Some(Action::Return),
                _ => None,
            }
        }
    }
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
                let _ = PaintDesktop(dc);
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
            if message == WM_DISPLAYCHANGE {
                let _ =
                    unsafe { PostMessageW(Some(hwnd), REPOSITION, WPARAM(0), LPARAM(0)) };
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
        WM_ENDSESSION if w.0 != 0 => crate::interaction::request_exit(0),
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}
