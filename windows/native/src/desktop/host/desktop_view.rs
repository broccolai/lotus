//! Isolated shell32 desktop host. Desktop extensions run in a supervised child.
//! The supervisor and dock must never load desktop shell extensions.
#![allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    clippy::transmute_ptr_to_ptr,
    reason = "windows-core COM macros"
)]
use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::time::Instant;

use windows::Win32::Foundation::{
    E_POINTER, HANDLE, HWND, LPARAM, LRESULT, POINT, S_OK, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint, MonitorFromWindow, RDW_ERASE,
    RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow,
};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree};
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
    WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETTINGCHANGE,
};
use windows::core::{
    HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, implement, interface, w,
};

use super::verified::desktop::DesktopApi;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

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

pub(super) fn start(api: &DesktopApi, parent: u32, with_services: bool) -> Result<()> {
    crate::window::dpi::enable_per_monitor_v2()?;
    // SAFETY: This child owns the shell browser STA for its whole lifetime.
    unsafe { OleInitialize(None)? };
    let _apartment = Apartment;
    run(api, parent, with_services)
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

fn monitor_message() -> u32 {
    use windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW;
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| unsafe {
        RegisterWindowMessageW(w!("Lotus.Desktop.RefreshMonitor"))
    })
}

// Only the browser STA updates the cached tray site. The message carries no
// handles. A delayed notification always resolves the current confirmed dock.
pub(super) fn dock_changed(host: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::GetShellWindow;
    let message = monitor_message();
    let mut pid = 0;
    unsafe {
        let shell = GetShellWindow();
        if message != 0
            && !shell.is_invalid()
            && GetWindowThreadProcessId(shell, Some(&raw mut pid)) != 0
            && super::view_process::owns(host, pid)
        {
            let _ = PostMessageW(Some(shell), message, WPARAM(0), LPARAM(0));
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

fn run(api: &DesktopApi, supervisor: u32, with_services: bool) -> Result<()> {
    let started = Instant::now();
    let desktop = Rc::new(Cell::new(HWND::default()));
    let anchor = DesktopAnchor::create()?;
    let site: ITraySite = Site {
        tray: anchor.0,
        desktop: Rc::clone(&desktop),
    }
    .into();
    let cookie = unsafe { (api.create)(site.as_raw()) };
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
    prime_wallpaper(list, started)?;
    let services = if with_services {
        Some(super::NativeController::begin_browser(window)?)
    } else {
        super::view_process::ready(window)?;
        None
    };
    crate::diagnostics::record_diagnostic("shell.desktop_view", "Browser pump starting");
    let result = unsafe { (api.pump)(cookie) };
    crate::diagnostics::record_diagnostic(
        "shell.desktop_view",
        &format!("Desktop message loop returned result={}", result.0),
    );
    if services.is_some_and(|controller| !controller.shutdown()) {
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
    let dock_changed = message >= 0xc000 && message == monitor_message();
    if dock_changed || matches!(message, WM_DISPLAYCHANGE | WM_SETTINGCHANGE) {
        let anchor = HWND(std::ptr::with_exposed_provenance_mut(anchor));
        let result = if dock_changed {
            refresh_monitor(anchor)
        } else {
            // The desktop can receive the broadcast before the dock moves.
            // Its destination is the primary display, which contains (0, 0).
            unsafe {
                let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
                SetPropW(anchor, w!("TaskbarMonitor"), Some(HANDLE(monitor.0)))
            }
        };
        if let Err(error) = result {
            crate::diagnostics::record_message("shell.desktop_monitor", &error.to_string());
        }
        if dock_changed {
            return LRESULT(0);
        }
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

thread_local! {
    // One browser STA per child. Paint completion is not evidence of visible pixels.
    static FIRST_PAINT: OnceCell<Instant> = const { OnceCell::new() };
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
    let result = unsafe { DefSubclassProc(hwnd, message, w, l) };
    if message == WM_PAINT {
        // Keep logging and file access off the window procedure's stack.
        FIRST_PAINT.with(|paint| {
            paint.get_or_init(Instant::now);
        });
    }
    result
}

fn prime_wallpaper(list: HWND, started: Instant) -> Result<()> {
    // GetWallpaper initializes the renderer's images. Never set a wallpaper
    // or record a personal path. Free even an empty multi-monitor result.
    let before = Instant::now();
    let loaded;
    unsafe {
        let wallpaper: IDesktopWallpaper =
            CoCreateInstance(&DesktopWallpaper, None, CLSCTX_LOCAL_SERVER)?;
        let path = wallpaper.GetWallpaper(PCWSTR::null())?;
        CoTaskMemFree(Some(path.0.cast()));
        loaded = Instant::now();
        RedrawWindow(
            Some(list),
            None,
            None,
            RDW_ERASE | RDW_INVALIDATE | RDW_UPDATENOW,
        )
        .ok()?;
    }
    // An absent timestamp means no list paint completed during priming.
    let redraw = loaded.elapsed();
    let paint = FIRST_PAINT.with(|paint| paint.get().copied());
    crate::diagnostics::record_diagnostic(
        "shell.desktop_visuals",
        &format!(
            "browser_ms={} wallpaper_query_ms={} redraw_ms={} list_paint_ms={}",
            (before - started).as_millis(),
            (loaded - before).as_millis(),
            redraw.as_millis(),
            paint.map_or_else(
                || "unknown".to_owned(),
                |at| (at - started).as_millis().to_string()
            )
        ),
    );
    Ok(())
}
