//! One hidden proxy per reserved display. Registration and all callbacks
//! stay on the dock thread. Dropping the group removes the entire reservation.
use std::cell::Cell;
use std::mem::size_of;

use lotus_core::fullscreen::ScreenRect;
use lotus_core::settings::DockSettings;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABM_ACTIVATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS,
    ABM_WINDOWPOSCHANGED, ABN_FULLSCREENAPP, ABN_POSCHANGED, APPBARDATA, DefSubclassProc,
    RemoveWindowSubclass, SHAppBarMessage, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, KillTimer, PostThreadMessageW, RegisterWindowMessageW,
    SWP_NOACTIVATE, SWP_NOZORDER, SetTimer, SetWindowPos, WINDOW_EX_STYLE, WM_ACTIVATE,
    WM_TIMER, WM_WINDOWPOSCHANGED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::w;

use super::{
    FULLSCREEN_NOTIFICATION_MESSAGE, ShellIntegrationError, ShellRecoverySource,
    queue_appbar_position_recovery,
};
use crate::platform::windows::display::{ScreenArea, primary_display, secondary_displays};
use crate::window::{AppBarLayout, DockWindow};
const RESERVATION_SUBCLASS_ID: usize = 0x4C4F_5455;
const POSITION_SETTLE_MS: u32 = 80;

pub(super) struct AppBars {
    primary: AppBarController,
    secondary: Vec<(ScreenArea, AppBarController)>,
}

impl AppBars {
    pub(super) fn register(
        dock: &DockWindow,
        settings: &DockSettings,
    ) -> Result<Self, ShellIntegrationError> {
        dock.clear_appbar_ownership();
        dock.refresh_placement(settings)?;
        let mut bars = Self {
            primary: AppBarController::register()?,
            secondary: Vec::new(),
        };
        if settings.show_on_all_monitors {
            for display in secondary_displays()? {
                bars.secondary
                    .push((display.bounds, AppBarController::register()?));
            }
        }
        bars.refresh_position(dock, settings)?;
        Ok(bars)
    }

    pub(super) fn matches_displays(
        &self,
        settings: &DockSettings,
    ) -> Result<bool, ShellIntegrationError> {
        if !settings.show_on_all_monitors {
            return Ok(self.secondary.is_empty());
        }
        let displays = secondary_displays()?;
        Ok(displays.len() == self.secondary.len()
            && self.secondary.iter().all(|(bounds, _)| {
                displays.iter().any(|display| display.bounds == *bounds)
            }))
    }

    pub(super) fn refresh_position(
        &self,
        dock: &DockWindow,
        settings: &DockSettings,
    ) -> Result<(), ShellIntegrationError> {
        let display = primary_display()?;
        let (width, height) = dock.client_size()?;
        let layout = AppBarLayout::new(
            display.bounds.into(),
            width,
            height,
            settings.bottom_offset,
            dock.dpi(),
        )?;
        let primary = self.primary.reserve(layout, display.work_area)?;
        let mut secondary = Vec::with_capacity(self.secondary.len());
        if !self.secondary.is_empty() {
            let displays = secondary_displays()?;
            for (bounds, bar) in &self.secondary {
                let Some(display) =
                    displays.iter().find(|display| display.bounds == *bounds)
                else {
                    // WM_DISPLAYCHANGE rebuilds ownership for the new topology.
                    continue;
                };
                let dpi = display.dpi()?;
                // Only the strip matters here. Each replica centers its actual content
                // width inside the shell bounds when the scene is measured.
                let layout = AppBarLayout::new(
                    (*bounds).into(),
                    1,
                    dpi.physical(settings.dock_height()),
                    settings.bottom_offset,
                    dpi.dpi(),
                )?;
                secondary.push((
                    *bounds,
                    bar.reserve(layout, display.work_area)?.reserved_rect(),
                ));
            }
        }
        dock.set_secondary_reservations(secondary);
        dock.apply_appbar_layout(primary, settings)?;
        Ok(())
    }

    pub(super) fn release_for_recovery(
        &mut self,
        source: ShellRecoverySource,
    ) -> Result<(), ShellIntegrationError> {
        self.primary.release_for_recovery(source)?;
        for (_, bar) in &mut self.secondary {
            bar.release_for_recovery(source)?;
        }
        Ok(())
    }
}

struct AppBarController {
    reservation: ReservationWindow,
    registered: bool,
    committed: Cell<Option<ScreenRect>>,
}

impl AppBarController {
    fn register() -> Result<Self, ShellIntegrationError> {
        let callback_message =
            unsafe { RegisterWindowMessageW(w!("Lotus.AppBar.Callback")) };
        if callback_message == 0 {
            return Err(ShellIntegrationError::CallbackRegistration);
        }

        let mut controller = Self {
            reservation: ReservationWindow::create(callback_message)?,
            registered: false,
            committed: Cell::new(None),
        };
        let mut data = appbar_data(controller.reservation.hwnd());
        data.uCallbackMessage = callback_message;
        if unsafe { SHAppBarMessage(ABM_NEW, &raw mut data) } == 0 {
            return Err(ShellIntegrationError::AppBarRejected("ABM_NEW"));
        }
        controller.registered = true;

        Ok(controller)
    }

    fn reserve(
        &self,
        layout: AppBarLayout,
        work_area: ScreenArea,
    ) -> Result<AppBarLayout, ShellIntegrationError> {
        let mut data = appbar_data(self.reservation.hwnd());
        data.uEdge = ABE_BOTTOM;
        data.rc = to_rect(layout.reserved_rect());
        unsafe { SHAppBarMessage(ABM_QUERYPOS, &raw mut data) };
        let queried = layout.with_shell_bounds(to_screen_rect(data.rc))?;
        data.rc = to_rect(queried.reserved_rect());
        // Explorer broadcasts changes to peer AppBars. Do not bounce unchanged
        // reservations between monitors or swallow a future unrelated notification.
        if self.committed.get() == Some(queried.reserved_rect())
            && work_area.bottom <= queried.reserved_rect().top
        {
            return Ok(queried);
        }
        if unsafe { SHAppBarMessage(ABM_SETPOS, &raw mut data) } == 0 {
            return Err(ShellIntegrationError::AppBarRejected("ABM_SETPOS"));
        }
        let negotiated = queried.with_shell_bounds(to_screen_rect(data.rc))?;
        if self.committed.get() != Some(negotiated.reserved_rect()) {
            self.reservation.move_to(negotiated.reserved_rect())?;
            self.committed.set(Some(negotiated.reserved_rect()));
        }
        Ok(negotiated)
    }

    fn release_for_recovery(
        &mut self,
        source: ShellRecoverySource,
    ) -> Result<(), ShellIntegrationError> {
        if source == ShellRecoverySource::TaskbarCreated {
            self.registered = false;
            return Ok(());
        }
        self.remove()
    }

    fn remove(&mut self) -> Result<(), ShellIntegrationError> {
        if !self.registered {
            return Ok(());
        }
        let mut data = appbar_data(self.reservation.hwnd());
        if unsafe { SHAppBarMessage(ABM_REMOVE, &raw mut data) } == 0 {
            return Err(ShellIntegrationError::AppBarRejected("ABM_REMOVE"));
        }
        self.registered = false;
        Ok(())
    }
}

struct ReservationCallback {
    message: u32,
    thread_id: u32,
    timer_pending: Cell<bool>,
}

struct ReservationWindow {
    hwnd: HWND,
    _callback: Box<ReservationCallback>,
}

impl ReservationWindow {
    fn create(callback_message: u32) -> Result<Self, windows::core::Error> {
        let extended_style = WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0);
        let hwnd = unsafe {
            CreateWindowExW(
                extended_style,
                w!("STATIC"),
                w!("Lotus AppBar Reservation"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )?
        };
        let thread_id = unsafe { GetCurrentThreadId() };
        let callback = Box::new(ReservationCallback {
            message: callback_message,
            thread_id,
            timer_pending: Cell::new(false),
        });
        let callback_pointer = std::ptr::from_ref(callback.as_ref()).addr();
        if !unsafe {
            SetWindowSubclass(
                hwnd,
                Some(reservation_subclass_proc),
                RESERVATION_SUBCLASS_ID,
                callback_pointer,
            )
        }
        .as_bool()
        {
            let _ = unsafe { DestroyWindow(hwnd) };
            return Err(windows::core::Error::from_thread());
        }
        Ok(Self {
            hwnd,
            _callback: callback,
        })
    }

    const fn hwnd(&self) -> HWND {
        self.hwnd
    }

    fn move_to(&self, rect: ScreenRect) -> Result<(), windows::core::Error> {
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
        }
        Ok(())
    }
}

impl Drop for ReservationWindow {
    fn drop(&mut self) {
        let _ = unsafe {
            RemoveWindowSubclass(
                self.hwnd,
                Some(reservation_subclass_proc),
                RESERVATION_SUBCLASS_ID,
            )
        };
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

unsafe extern "system" fn reservation_subclass_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass_id: usize,
    callback_pointer: usize,
) -> LRESULT {
    let callback =
        std::ptr::with_exposed_provenance::<ReservationCallback>(callback_pointer);
    let callback = unsafe { &*callback };
    // The boxed callback lives until subclass removal on this same UI thread.
    // A bounded timer merges bursts without postponing work indefinitely.
    if message == WM_TIMER && wparam.0 == RESERVATION_SUBCLASS_ID {
        let _ = unsafe { KillTimer(Some(hwnd), RESERVATION_SUBCLASS_ID) };
        if callback.timer_pending.replace(false) {
            queue_appbar_position_recovery(hwnd);
        }
        return LRESULT(0);
    }
    if matches!(message, WM_ACTIVATE | WM_WINDOWPOSCHANGED) {
        let event = if message == WM_ACTIVATE {
            ABM_ACTIVATE
        } else {
            ABM_WINDOWPOSCHANGED
        };
        let mut data = appbar_data(hwnd);
        unsafe { SHAppBarMessage(event, &raw mut data) };
    }
    if message != callback.message {
        return unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    }
    if wparam.0 == usize::try_from(ABN_FULLSCREENAPP).unwrap_or(2) {
        let fullscreen = usize::from(lparam.0 != 0);
        let _ = unsafe {
            PostThreadMessageW(
                callback.thread_id,
                FULLSCREEN_NOTIFICATION_MESSAGE,
                WPARAM(fullscreen),
                LPARAM(0),
            )
        };
        return LRESULT(0);
    }
    if wparam.0 == usize::try_from(ABN_POSCHANGED).unwrap_or(1) {
        if !callback.timer_pending.replace(true)
            && unsafe {
                SetTimer(
                    Some(hwnd),
                    RESERVATION_SUBCLASS_ID,
                    POSITION_SETTLE_MS,
                    None,
                )
            } == 0
        {
            callback.timer_pending.set(false);
            queue_appbar_position_recovery(hwnd);
        }
        return LRESULT(0);
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

impl Drop for AppBarController {
    fn drop(&mut self) {
        let _ = self.remove();
    }
}

fn appbar_data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: appbar_data_size(),
        hWnd: hwnd,
        lParam: LPARAM(0),
        ..APPBARDATA::default()
    }
}

const fn to_rect(rect: ScreenRect) -> RECT {
    RECT {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

const fn to_screen_rect(rect: RECT) -> ScreenRect {
    ScreenRect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "APPBARDATA is a fixed Win32 ABI structure"
)]
const fn appbar_data_size() -> u32 {
    size_of::<APPBARDATA>() as u32
}
