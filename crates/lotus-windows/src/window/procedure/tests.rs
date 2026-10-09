use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GWLP_USERDATA, SetWindowLongPtrW, WINDOW_EX_STYLE,
    WS_POPUP,
};
use windows::core::w;

use super::{WindowClass, WindowKind, WindowState, window_kind, with_window_state};
use crate::platform::windows::native_window::{WindowCreation, current_instance};

#[test]
fn foreign_window_userdata_is_never_interpreted_as_lotus_state() {
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("foreign userdata regression"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        )
    }
    .unwrap();
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1) };
    let observed = window_kind(hwnd);
    unsafe { DestroyWindow(hwnd) }.unwrap();
    assert_eq!(observed, None);
}

#[test]
fn owned_state_survives_reentrant_destruction_and_leaves_the_registry() {
    let class = WindowClass::register(current_instance().unwrap()).unwrap();
    let window = class
        .create_window(
            WindowCreation {
                title: "registry lifetime regression",
                extended_style: WINDOW_EX_STYLE::default(),
                style: WS_POPUP,
                x: 0,
                y: 0,
                width: 1,
                height: 1,
                owner: None,
            },
            Box::new(WindowState::settings()),
        )
        .unwrap();
    let hwnd = window.hwnd();
    assert_eq!(window_kind(hwnd), Some(WindowKind::Settings));
    with_window_state(hwnd, |state| {
        unsafe { DestroyWindow(hwnd) }.unwrap();
        assert_eq!(window_kind(hwnd), None);
        assert_eq!(state.kind(), WindowKind::Settings);
    });
    assert_eq!(window_kind(hwnd), None);
}
