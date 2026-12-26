use lotus_ui::geometry::DpiScale;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, HGDIOBJ, RGN_AND,
    ScreenToClient, SetWindowRgn,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetWindowRect, HTCLIENT, MA_NOACTIVATE, PostMessageW,
    SPI_SETCLIENTAREAANIMATION, SPI_SETWORKAREA, SWP_NOACTIVATE, SWP_NOZORDER,
    SetWindowPos, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_MOUSEACTIVATE, WM_NCCREATE, WM_NCDESTROY, WM_SETCURSOR, WM_SETTINGCHANGE, WM_SIZE,
};

use super::{
    DismissReason, DockContextRequest, SignedPoint, SwitcherEvent, WindowKind,
    clear_window_state, initialize_window_state, is_context_menu_window,
    is_dock_context_window, is_dock_window, is_search_window, low_word,
    push_context_request, push_dpi_event, push_event, push_resize_event, request_dismiss,
    window_kind, with_window_state,
};
use crate::window::interaction::{key_is_pressed, request_exit};

pub(super) fn dispatch(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    match message {
        WM_NCCREATE => {
            initialize_window_state(hwnd, lparam);
            None
        }
        WM_NCDESTROY => {
            clear_window_state(hwnd);
            None
        }
        WM_MOUSEACTIVATE if is_nonactivating_window(hwnd) => {
            Some(LRESULT(isize::try_from(MA_NOACTIVATE).unwrap_or_default()))
        }
        WM_SETCURSOR
            if low_word(lparam.0.cast_unsigned()) == HTCLIENT
                && apply_pointer_cursor(hwnd) =>
        {
            Some(LRESULT(1))
        }
        WM_CONTEXTMENU
            if is_context_menu_window(hwnd)
                || is_dock_context_window(hwnd)
                || is_search_window(hwnd) =>
        {
            push_context_request(hwnd, context_request(hwnd, lparam));
            Some(LRESULT(0))
        }
        crate::window::messages::DISPLAY_REFRESH if is_dock_window(hwnd) => {
            with_window_state(hwnd, |state| state.display_refresh_pending.set(false));
            Some(LRESULT(0))
        }
        WM_DISPLAYCHANGE if is_dock_window(hwnd) => {
            request_display_refresh(hwnd, message);
            Some(LRESULT(0))
        }
        WM_SETTINGCHANGE
            if wparam.0 == SPI_SETCLIENTAREAANIMATION.0 as usize
                && is_dock_window(hwnd) =>
        {
            push_event(hwnd, super::DockEvent::AnimationFrame);
            None
        }
        WM_SETTINGCHANGE
            if wparam.0 == SPI_SETWORKAREA.0 as usize && is_dock_window(hwnd) =>
        {
            request_display_refresh(hwnd, message);
            None
        }
        WM_SIZE => {
            apply_configured_region(hwnd);
            let (width, height) = size_from_lparam(lparam);
            push_resize_event(hwnd, width, height);
            Some(LRESULT(0))
        }
        WM_DPICHANGED => {
            let result = apply_dpi_change(hwnd, wparam, lparam);
            if is_dock_window(hwnd) {
                request_display_refresh(hwnd, message);
            }
            Some(result)
        }
        WM_CLOSE => Some(dispatch_close_message(hwnd)),
        WM_DESTROY => {
            stop_animation_timer(hwnd);
            if is_dock_window(hwnd) {
                request_exit(0);
            }
            Some(LRESULT(0))
        }
        _ => None,
    }
}

// Sent broadcasts never pass through the queued message loop. Collapse
// changes into one recovery after the DPI and resize events have drained.
fn request_display_refresh(hwnd: HWND, cause: u32) {
    with_window_state(hwnd, |state| {
        if state.display_refresh_pending.replace(true) {
            return;
        }
        // SAFETY: This dock owns the HWND and no borrowed data is posted.
        let posted = unsafe {
            PostMessageW(
                Some(hwnd),
                crate::window::messages::DISPLAY_REFRESH,
                WPARAM(cause as usize),
                LPARAM(0),
            )
        };
        if posted.is_err() {
            state.display_refresh_pending.set(false);
        }
    });
}

fn is_nonactivating_window(hwnd: HWND) -> bool {
    matches!(
        window_kind(hwnd),
        Some(WindowKind::Dock | WindowKind::DockReplica | WindowKind::Status)
    )
}
fn apply_pointer_cursor(hwnd: HWND) -> bool {
    let mut applied = false;
    with_window_state(hwnd, |state| {
        applied = state.pointer_cursor.get().apply().is_ok();
    });
    applied
}

fn dispatch_close_message(hwnd: HWND) -> LRESULT {
    match window_kind(hwnd) {
        Some(WindowKind::Search) => request_dismiss(hwnd, DismissReason::Cancelled),
        Some(WindowKind::ContextMenu) => {
            request_dismiss(hwnd, DismissReason::Cancelled);
        }
        Some(WindowKind::Switcher) => {
            push_event(hwnd, SwitcherEvent::CloseRequested);
        }
        Some(WindowKind::Dock | WindowKind::DockReplica | WindowKind::Status) | None => {
            let _ = unsafe { DestroyWindow(hwnd) };
        }
    }
    LRESULT(0)
}

fn apply_dpi_change(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let bounds = unsafe { &*(lparam.0 as *const RECT) };
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    };
    apply_configured_region(hwnd);
    push_dpi_event(hwnd, u32::try_from(wparam.0 & 0xFFFF).unwrap_or_default());
    LRESULT(0)
}

fn apply_configured_region(hwnd: HWND) {
    with_window_state(hwnd, |state| {
        apply_rounded_region(hwnd, state.corner_radius.get());
    });
}
fn stop_animation_timer(hwnd: HWND) {
    with_window_state(hwnd, |state| {
        let _ = state.set_animation_active(hwnd, false);
        let _ = state.set_mascot_animation_deadline(hwnd, None);
    });
}
fn size_from_lparam(lparam: LPARAM) -> (u32, u32) {
    let packed = lparam.0.cast_unsigned();
    (
        u32::try_from(packed & 0xFFFF).unwrap_or_default(),
        u32::try_from((packed >> 16) & 0xFFFF).unwrap_or_default(),
    )
}
fn signed_point_from_lparam(lparam: LPARAM) -> SignedPoint {
    let packed = lparam.0.cast_unsigned();
    let x = i16::from_ne_bytes(
        u16::try_from(packed & 0xFFFF)
            .unwrap_or_default()
            .to_ne_bytes(),
    );
    let y = i16::from_ne_bytes(
        u16::try_from((packed >> 16) & 0xFFFF)
            .unwrap_or_default()
            .to_ne_bytes(),
    );
    SignedPoint {
        x: i32::from(x),
        y: i32::from(y),
    }
}

fn context_request(hwnd: HWND, lparam: LPARAM) -> DockContextRequest {
    let shift_held = key_is_pressed(VK_SHIFT);
    if lparam.0 == -1 {
        return DockContextRequest::Keyboard { shift_held };
    }
    let screen = signed_point_from_lparam(lparam);
    let mut client = POINT {
        x: screen.x,
        y: screen.y,
    };
    let client = if unsafe { ScreenToClient(hwnd, &raw mut client) }.as_bool() {
        SignedPoint {
            x: client.x,
            y: client.y,
        }
    } else {
        screen
    };
    DockContextRequest::Pointer {
        screen,
        client,
        shift_held,
    }
}

pub fn apply_rounded_region(hwnd: HWND, radius_dips: u32) {
    apply_auto_hide_region(hwnd, radius_dips, i32::MAX);
}

pub fn apply_auto_hide_region(hwnd: HWND, radius_dips: u32, visible_height: i32) {
    if radius_dips == 0 && visible_height == i32::MAX {
        let _ = unsafe { SetWindowRgn(hwnd, None, true) };
        return;
    }
    let mut bounds = RECT::default();
    if unsafe { GetWindowRect(hwnd, &raw mut bounds) }.is_err() {
        return;
    }
    let region = if radius_dips == 0 {
        unsafe {
            CreateRectRgn(
                0,
                0,
                bounds.right - bounds.left + 1,
                bounds.bottom - bounds.top + 1,
            )
        }
    } else {
        let diameter = DpiScale::from_system(unsafe { GetDpiForWindow(hwnd) })
            .physical_i32(radius_dips)
            .max(1)
            * 2;
        unsafe {
            CreateRoundRectRgn(
                0,
                0,
                bounds.right - bounds.left + 1,
                bounds.bottom - bounds.top + 1,
                diameter,
                diameter,
            )
        }
    };
    if region.is_invalid() {
        return;
    }
    if visible_height != i32::MAX {
        let clip = unsafe {
            CreateRectRgn(0, 0, bounds.right - bounds.left + 1, visible_height.max(0))
        };
        if clip.is_invalid() {
            let _ = unsafe { DeleteObject(HGDIOBJ::from(region)) };
            return;
        }
        let _ = unsafe { CombineRgn(Some(region), Some(region), Some(clip), RGN_AND) };
        let _ = unsafe { DeleteObject(HGDIOBJ::from(clip)) };
    }
    if unsafe { SetWindowRgn(hwnd, Some(region), true) } == 0 {
        let _ = unsafe { DeleteObject(HGDIOBJ::from(region)) };
    }
}
