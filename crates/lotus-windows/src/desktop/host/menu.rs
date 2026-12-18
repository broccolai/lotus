//! Desktop extension handlers run only in a disposable menu process. Never
//! load third-party context menu DLLs in the desktop supervisor or dock.
use std::error::Error;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
use windows::Win32::UI::Shell::{
    CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFOEX, DefSubclassProc, IContextMenu,
    IContextMenu2, IContextMenu3, RemoveWindowSubclass, SHGetDesktopFolder,
    SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, CreateWindowExW, DestroyMenu,
    DestroyWindow, GetWindowThreadProcessId, HMENU, MF_POPUP, MF_SEPARATOR, MF_STRING,
    PostMessageW, SW_SHOWNORMAL, SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, WM_APP, WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM, WM_MENUCHAR,
    WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{Interface, PCSTR, w};

use super::Action;

pub(super) const SELECT: u32 = WM_APP + 56;
pub(super) const FALLBACK: u32 = WM_APP + 57;
pub(super) const SIGN_OUT: i32 = 5;
const FIRST: u32 = 100;
const LAST: u32 = 0x6fff;
const POSITION: &str = "LOTUS_DESKTOP_MENU_POSITION";
const PARENT: &str = "LOTUS_DESKTOP_MENU_HOST";
const LAB: &str = "LOTUS_DESKTOP_MENU_LAB";

pub(super) fn point(value: usize) -> (i32, i32) {
    let b = value.to_le_bytes();
    (
        i32::from(i16::from_le_bytes([b[0], b[1]])),
        i32::from(i16::from_le_bytes([b[2], b[3]])),
    )
}

pub(super) fn recovery_requested() -> bool {
    unsafe { GetAsyncKeyState(i32::from(VK_CONTROL.0)) < 0 }
}

pub(super) fn launch((x, y): (i32, i32), rehearsal: bool) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let packed = (x.cast_unsigned() & 0xffff) | (y.cast_unsigned() << 16);
    let Ok(child) = std::process::Command::new(exe)
        .arg("--desktop-menu")
        .env(POSITION, packed.to_string())
        .env(PARENT, std::process::id().to_string())
        .env(
            LAB,
            if rehearsal {
                "1"
            } else {
                "0"
            },
        )
        .spawn()
    else {
        return false;
    };
    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    true
}

pub(super) fn action(id: i32) -> Option<Action> {
    match id {
        1 => Some(Action::Files),
        2 => Some(Action::TaskManager),
        3 => Some(Action::Restart),
        4 => Some(Action::Return),
        _ => None,
    }
}

pub(super) fn recovery(rehearsal: bool) -> windows::core::Result<HMENU> {
    let exit = if rehearsal {
        w!("End rehearsal")
    } else {
        w!("Return to Windows")
    };
    unsafe {
        let menu = CreatePopupMenu()?;
        let _ = AppendMenuW(menu, MF_STRING, 1, w!("Open Files"));
        let _ = AppendMenuW(menu, MF_STRING, 2, w!("Task Manager"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, 3, w!("Restart Lotus"));
        let _ = AppendMenuW(menu, MF_STRING, 4, exit);
        if !rehearsal {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING, SIGN_OUT as usize, w!("Sign out..."));
        }
        Ok(menu)
    }
}

pub fn show_desktop_menu() -> Result<(), Box<dyn Error>> {
    let host = super::host().ok_or("Desktop host not found")?;
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(host, Some(&raw mut pid)) };
    if pid != std::env::var(PARENT)?.parse::<u32>()? {
        return Err("Desktop host changed".into());
    }
    let packed = std::env::var(POSITION)?.parse::<usize>()?;
    let rehearsal = std::env::var(LAB)? == "1";
    crate::dpi::enable_per_monitor_v2()?;
    let selection = match choose(point(packed), rehearsal) {
        Ok(Some(choice)) => (SELECT, choice),
        Ok(None) => return Ok(()),
        Err(error) => {
            crate::diagnostics::record_message("desktop.menu", &error.to_string());
            (FALLBACK, packed)
        }
    };
    unsafe {
        PostMessageW(Some(host), selection.0, WPARAM(selection.1), LPARAM(0))?;
    }
    Ok(())
}

struct Owner(HWND);
impl Owner {
    fn new(x: i32, y: i32) -> windows::core::Result<Self> {
        unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Lotus desktop menu"),
                WS_POPUP,
                x,
                y,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .map(Self)
        }
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}
struct Popup(HMENU);
impl Drop for Popup {
    fn drop(&mut self) {
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

pub(super) fn choose_recovery((x, y): (i32, i32), rehearsal: bool) -> Option<i32> {
    // The background is deliberately nonactivating and may be hidden. Give
    // the modal menu its own foreground owner so outside clicks dismiss it.
    let owner = Owner::new(x, y).ok()?;
    let menu = Popup(recovery(rehearsal).ok()?);
    unsafe {
        let _ = SetForegroundWindow(owner.0);
        Some(
            TrackPopupMenu(
                menu.0,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                x,
                y,
                None,
                owner.0,
                None,
            )
            .0,
        )
    }
}

fn choose((x, y): (i32, i32), rehearsal: bool) -> Result<Option<usize>, Box<dyn Error>> {
    let _apt = crate::com::SingleThreadedApartment::enter()?;
    // The UI thread owns all handles and COM references until the menu closes.
    unsafe {
        let owner = Owner::new(x, y)?;
        let desktop = SHGetDesktopFolder()?;
        let context: IContextMenu = desktop.CreateViewObject(owner.0)?;
        let menu = Popup(CreatePopupMenu()?);
        context
            .QueryContextMenu(menu.0, 0, FIRST, LAST, CMF_NORMAL)
            .ok()?;
        AppendMenuW(menu.0, MF_SEPARATOR, 0, None)?;
        let controls = Popup(recovery(rehearsal)?);
        AppendMenuW(menu.0, MF_POPUP, controls.0.0.addr(), w!("Lotus"))?;
        std::mem::forget(controls); // Parent menu now owns the submenu.
        // The borrowed context remains alive and stationary throughout the modal loop.
        SetWindowSubclass(owner.0, Some(forward), 1, (&raw const context).addr()).ok()?;
        let _ = SetForegroundWindow(owner.0);
        let choice = TrackPopupMenu(
            menu.0,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            x,
            y,
            None,
            owner.0,
            None,
        )
        .0;
        let _ = RemoveWindowSubclass(owner.0, Some(forward), 1);
        if choice == SIGN_OUT && !rehearsal {
            crate::desktop::confirm_sign_out(crate::WindowHandle::from_raw(owner.0));
            return Ok(None);
        }
        if action(choice).is_some() {
            return Ok(Some(usize::try_from(choice)?));
        }
        let choice = choice.cast_unsigned();
        if (FIRST..=LAST).contains(&choice) {
            let info = CMINVOKECOMMANDINFOEX {
                cbSize: u32::try_from(size_of::<CMINVOKECOMMANDINFOEX>())?,
                hwnd: owner.0,
                fMask: CMIC_MASK_PTINVOKE,
                ptInvoke: POINT { x, y },
                lpVerb: PCSTR(std::ptr::without_provenance((choice - FIRST) as usize)),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            if let Err(error) = context.InvokeCommand((&raw const info).cast()) {
                crate::diagnostics::record_error("desktop.menu.invoke", &error);
            }
        }
        Ok(None)
    }
}

unsafe extern "system" fn forward(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    if matches!(
        message,
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR
    ) {
        // The subclass is scoped to TrackPopupMenu in choose.
        let context = unsafe { &*std::ptr::with_exposed_provenance::<IContextMenu>(data) };
        if let Ok(menu) = context.cast::<IContextMenu3>() {
            let mut result = LRESULT(0);
            if unsafe { menu.HandleMenuMsg2(message, w, l, Some(&raw mut result)) }.is_ok()
            {
                return result;
            }
        } else if let Ok(menu) = context.cast::<IContextMenu2>()
            && unsafe { menu.HandleMenuMsg(message, w, l) }.is_ok()
        {
            return LRESULT(0);
        }
    }
    unsafe { DefSubclassProc(hwnd, message, w, l) }
}
