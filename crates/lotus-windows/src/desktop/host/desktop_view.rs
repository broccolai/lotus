//! Isolated shell32 desktop host. Desktop extensions run in a supervised child.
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

use windows::Win32::Foundation::{E_POINTER, HANDLE, HWND, LPARAM, LRESULT, S_OK, WPARAM};
use windows::Win32::Graphics::Gdi::{
    MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow, RDW_ERASE, RDW_INVALIDATE, RDW_UPDATENOW,
    RedrawWindow,
};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{
    DefSubclassProc, DesktopWallpaper, IDesktopWallpaper, RemoveWindowSubclass,
    SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DestroyWindow, FindWindowExW, GetMessagePos,
    GetPropW, GetWindowThreadProcessId, HWND_MESSAGE, PostMessageW, RemovePropW,
    SendMessageW, SetPropW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_DISPLAYCHANGE, WM_NCDESTROY,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETTINGCHANGE,
};
use windows::core::{
    BOOL, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCSTR, PCWSTR, implement, interface,
    w,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub(super) const SHELL32: [u8; 32] = [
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

#[cfg(debug_assertions)]
pub fn check_native_desktop() -> Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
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
    // The supervisor sets process DPI awareness before it creates any windows.
    if parent.pid != std::process::id() {
        crate::dpi::enable_per_monitor_v2()?;
    }
    unsafe { OleInitialize(None)? };
    let _apartment = Apartment;
    run(parent.pid, false)
}

pub(super) fn start(parent: u32) -> Result<()> {
    crate::dpi::enable_per_monitor_v2()?;
    // SAFETY: This child owns the shell browser STA for its whole lifetime.
    unsafe { OleInitialize(None)? };
    let _apartment = Apartment;
    run(parent, true)
}

// CDesktopBrowser caches the site HWND at creation and reads TaskbarMonitor
// from it on every repaint. The actual tray dies with the dock. Keep this
// zero-size window on the desktop STA for the whole browser lifetime.
struct DesktopAnchor(HWND);

impl DesktopAnchor {
    fn create() -> Result<Self> {
        let anchor = Self(unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                PCWSTR::null(),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )?
        });
        refresh_monitor(anchor.0)?;
        Ok(anchor)
    }
}

impl Drop for DesktopAnchor {
    fn drop(&mut self) {
        unsafe {
            let _ = RemovePropW(self.0, w!("TaskbarMonitor"));
            let _ = DestroyWindow(self.0);
        }
    }
}

fn refresh_monitor(anchor: HWND) -> windows::core::Result<()> {
    // During a dock restart the primary display is still a valid paint target.
    let pid = super::host().map_or(0, |host| unsafe {
        u32::try_from(GetPropW(host, super::RESPONSIVE_DOCK).0.addr()).unwrap_or_default()
    });
    let dock = super::dock(pid).unwrap_or_default();
    unsafe {
        let monitor = MonitorFromWindow(dock, MONITOR_DEFAULTTOPRIMARY);
        SetPropW(anchor, w!("TaskbarMonitor"), Some(HANDLE(monitor.0)))
    }
}

fn run(supervisor: u32, supervised: bool) -> Result<()> {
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
    let anchor = DesktopAnchor::create()?;
    let site: ITraySite = Site {
        tray: anchor.0,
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
    // Explorer registers the desktop API (including IDesktopWallpaper) before
    // requesting visuals, then lets the browser finish initialization.
    // The last parameter is zero because we have no Explorer logon task.
    // Only address the window supplied by our own synchronous callback.
    for (message, flags) in [(0x45e, 0), (0x45c, 3), (0x45b, 0)] {
        unsafe { SendMessageW(window, message, Some(WPARAM(flags)), Some(LPARAM(0))) };
    }
    let tray = anchor.0;
    unsafe {
        SetWindowSubclass(window, Some(display_change), 1, tray.0.expose_provenance())
            .ok()?;
    }
    let view = unsafe {
        FindWindowExW(Some(window), None, w!("SHELLDLL_DefView"), PCWSTR::null())?
    };
    let list =
        unsafe { FindWindowExW(Some(view), None, w!("SysListView32"), PCWSTR::null())? };
    // The list belongs to this STA. Store only an integer, never a borrowed
    // pointer that could outlive the pump during shutdown.
    unsafe { SetWindowSubclass(list, Some(recovery), 1, supervisor as usize).ok()? };
    prime_wallpaper(list)?;
    // Pump the browser STA throughout controller initialization. Shell32
    // may make synchronous calls back into this apartment during Start.
    let (stop, requested) = std::sync::mpsc::channel::<()>();
    let services = if supervised {
        let tid = unsafe { GetCurrentThreadId() };
        let address = window.0.addr();
        Some(
            std::thread::Builder::new()
                .name("desktop-controller".into())
                .spawn(move || {
                    let result = super::NativeTrial::begin_desktop();
                    let hwnd = HWND(std::ptr::with_exposed_provenance_mut(address));
                    match result {
                        Ok(controller) if super::view_process::ready(hwnd).is_ok() => {
                            while !controller.finished() {
                                if !matches!(
                                    requested.recv_timeout(
                                        std::time::Duration::from_millis(250)
                                    ),
                                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                                ) {
                                    return controller.shutdown();
                                }
                            }
                        }
                        _ => {}
                    }
                    // Startup failure or unexpected service exit releases this browser.
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
                            tid,
                            windows::Win32::UI::WindowsAndMessaging::WM_QUIT,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    false
                })?,
        )
    } else {
        None
    };
    crate::diagnostics::record_message("shell.desktop_view", "Native view ready");
    let _ = unsafe { pump(cookie) };
    drop(stop);
    if let Some(services) = services
        && !services.join().unwrap_or(false)
    {
        return Err("Desktop controller did not shut down cleanly".into());
    }
    Ok(())
}

unsafe extern "system" fn display_change(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    anchor: usize,
) -> LRESULT {
    if matches!(message, WM_DISPLAYCHANGE | WM_SETTINGCHANGE) {
        let _ = refresh_monitor(HWND(std::ptr::with_exposed_provenance_mut(anchor)));
    }
    if message == WM_NCDESTROY {
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(display_change), id) };
    }
    let result = unsafe { DefSubclassProc(hwnd, message, w, l) };
    if message == WM_DISPLAYCHANGE {
        // Rotation can arrive without a monitor device change. Schedule the
        // same local refresh as CDesktopBrowser's device-change handler.
        // Shell32 computes the virtual bounds, wallpaper and icon layout.
        let _ = unsafe { PostMessageW(Some(hwnd), 0x44b, WPARAM(0), LPARAM(0)) };
    }
    result
}

unsafe extern "system" fn recovery(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    supervisor: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(recovery), id) };
    }
    if matches!(message, WM_RBUTTONDOWN | WM_RBUTTONUP)
        && super::menu::recovery_requested()
        && let Some(host) = super::host()
    {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(host, Some(&raw mut pid)) };
        if pid as usize == supervisor {
            if message == WM_RBUTTONUP {
                unsafe {
                    let _ = AllowSetForegroundWindow(pid);
                    let point = WPARAM(GetMessagePos() as usize);
                    let _ =
                        PostMessageW(Some(host), super::menu::FALLBACK, point, LPARAM(0));
                }
            }
            return LRESULT(0);
        }
    }
    unsafe { DefSubclassProc(hwnd, message, w, l) }
}

fn prime_wallpaper(list: HWND) -> Result<()> {
    // GetWallpaper initializes the renderer's images. Never set a wallpaper
    // or record a personal path. Free even an empty multi-monitor result.
    unsafe {
        let wallpaper: IDesktopWallpaper =
            CoCreateInstance(&DesktopWallpaper, None, CLSCTX_LOCAL_SERVER)?;
        let path = wallpaper.GetWallpaper(PCWSTR::null())?;
        CoTaskMemFree(Some(path.0.cast()));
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
