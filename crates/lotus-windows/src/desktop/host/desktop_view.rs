//! Isolated shell32 desktop host. Only available in a debug lab process.
//! The supervisor and dock must never load desktop shell extensions.
#![allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    clippy::transmute_ptr_to_ptr,
    reason = "windows-core COM macros"
)]
use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;

use windows::Win32::Foundation::{E_POINTER, HWND, LPARAM, S_OK, WPARAM};
use windows::Win32::Graphics::Gdi::{
    RDW_ERASE, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow,
};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetPropW, GetWindowThreadProcessId, SendMessageW,
};
use windows::core::{
    BOOL, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCSTR, PCWSTR, implement, interface,
    w,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const SHELL32: [u8; 32] = [
    0x54, 0xbe, 0x3e, 0xfc, 0x4d, 0xfd, 0xb3, 0xf4, 0x20, 0x12, 0x72, 0x2e, 0x68, 0x94,
    0xbb, 0xb8, 0xad, 0x3b, 0x8d, 0x45, 0xd3, 0xf3, 0x38, 0x46, 0x73, 0x3a, 0xf2, 0x7f,
    0xdd, 0x10, 0x0c, 0xd8,
];

// Private, local IID for the base callback passed directly to SHCreateDesktop.
// Never advertise Explorer's extended desk tray interfaces.
#[interface("40368f42-73cd-42be-af64-579d88e2ea12")]
unsafe trait ITraySite: IUnknown {
    fn state(&self) -> u32;
    fn tray(&self, out: *mut HWND) -> HRESULT;
    fn desktop(&self, window: HWND) -> HRESULT;
    fn set_var(&self, key: i32, value: u32) -> HRESULT;
}

#[implement(ITraySite, Agile = false)]
struct Site {
    tray: HWND,
    desktop: Rc<Cell<HWND>>,
}

impl ITraySite_Impl for Site_Impl {
    unsafe fn state(&self) -> u32 {
        0
    }
    unsafe fn tray(&self, out: *mut HWND) -> HRESULT {
        if out.is_null() {
            return E_POINTER;
        }
        // The shell supplies a writable HWND slot for the duration of this call.
        unsafe { out.write(self.tray) };
        S_OK
    }
    unsafe fn desktop(&self, window: HWND) -> HRESULT {
        self.desktop.set(window);
        S_OK
    }
    unsafe fn set_var(&self, _: i32, _: u32) -> HRESULT {
        S_OK
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { OleUninitialize() };
    }
}

pub fn check_native_desktop() -> Result<()> {
    if !super::native_trial::is_disposable_guest()? {
        return Err("The desktop probe requires the disposable guest".into());
    }
    let parent = super::Supervisor::inherited().ok_or("Missing supervisor")?;
    let tray = unsafe { FindWindowW(w!("Shell_TrayWnd"), w!("Lotus Notification Area"))? };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(tray, Some(&raw mut pid)) };
    if !parent.active_sign_in()
        || !super::responsive(pid)
        || super::another_desktop(pid)
        || unsafe { GetPropW(tray, w!("TaskbarMonitor")) }.is_invalid()
        || unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.is_ok()
    {
        return Err("Expected a supervised Lotus tray and no desktop view".into());
    }
    super::verified::verify(&[], "shell32.dll", SHELL32)?;
    crate::dpi::enable_per_monitor_v2()?;
    unsafe { OleInitialize(None)? };
    let _apartment = Apartment;
    run(tray)
}

fn run(tray: HWND) -> Result<()> {
    type Create = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
    type Pump = unsafe extern "system" fn(*mut c_void) -> BOOL;
    // Only the inspected x64 system DLL has this private ordinal pair. The
    // opaque cookie moves directly into its matching loop, on the same STA.
    let module = unsafe { GetModuleHandleW(w!("shell32.dll"))? };
    let ordinal = |id| {
        unsafe { GetProcAddress(module, PCSTR(std::ptr::without_provenance(id))) }
            .ok_or("Missing desktop export")
    };
    let create: Create = unsafe { std::mem::transmute(ordinal(200)?) };
    let pump: Pump = unsafe { std::mem::transmute(ordinal(201)?) };
    let desktop = Rc::new(Cell::new(HWND::default()));
    let site: ITraySite = Site {
        tray,
        desktop: Rc::clone(&desktop),
    }
    .into();
    let cookie = unsafe { create(site.as_raw()) };
    let window = desktop.get();
    if cookie.is_null()
        || window.is_invalid()
        || unsafe { GetWindowThreadProcessId(window, None) != GetCurrentThreadId() }
    {
        return Err("Missing local desktop window".into());
    }
    // CTray::_StartWaitForDesktopVisuals requests both background and icons.
    // Only address the window supplied by our own synchronous creation callback.
    unsafe { SendMessageW(window, 0x45c, Some(WPARAM(3)), Some(LPARAM(0))) };
    prime_wallpaper(window)?;
    crate::diagnostics::record_message("shell.desktop_view", "Native view ready");
    unsafe { pump(cookie) }.ok()?;
    Ok(())
}

fn prime_wallpaper(window: HWND) -> Result<()> {
    // GetWallpaper initializes the renderer's images. Never set a wallpaper
    // or record a personal path. Free even an empty multi-monitor result.
    unsafe {
        let wallpaper: IDesktopWallpaper =
            CoCreateInstance(&DesktopWallpaper, None, CLSCTX_LOCAL_SERVER)?;
        let path = wallpaper.GetWallpaper(PCWSTR::null())?;
        CoTaskMemFree(Some(path.0.cast()));
        let view =
            FindWindowExW(Some(window), None, w!("SHELLDLL_DefView"), PCWSTR::null())?;
        let list = FindWindowExW(Some(view), None, w!("SysListView32"), PCWSTR::null())?;
        RedrawWindow(
            Some(list),
            None,
            None,
            RDW_ERASE | RDW_INVALIDATE | RDW_UPDATENOW,
        )
        .ok()?;
    }
    Ok(())
}
