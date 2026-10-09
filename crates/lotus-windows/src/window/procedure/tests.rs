use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GWLP_USERDATA, SetWindowLongPtrW, WINDOW_EX_STYLE,
    WM_CANCELMODE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_TIMER, WS_POPUP,
};
use windows::core::w;

use super::{WindowClass, WindowKind, WindowState, window_kind, with_window_state};
use crate::platform::windows::native_window::{WindowCreation, current_instance};

// The native class has one process-wide name; serialize tests that own it.
static CLASS_TESTS: Mutex<()> = Mutex::new(());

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
    let _class_test = CLASS_TESTS.lock().unwrap();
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

#[test]
fn popup_clicks_require_a_press_that_survives_cancellation_and_event_clearing() {
    let _class_test = CLASS_TESTS.lock().unwrap();
    let class = WindowClass::register(current_instance().unwrap()).unwrap();
    for state in [WindowState::search(), WindowState::switcher()] {
        let window = class
            .create_window(
                WindowCreation {
                    title: "popup click ownership regression",
                    extended_style: WINDOW_EX_STYLE::default(),
                    style: WS_POPUP,
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                    owner: None,
                },
                Box::new(state),
            )
            .unwrap();
        let hwnd = window.hwnd();
        // Clear resize and DPI events produced by creating the window.
        window.state().clear_events();
        super::pointer_capture::dispatch(hwnd, WM_LBUTTONUP, LPARAM(0));
        assert!(!window.state().has_pending_events());

        super::pointer_capture::dispatch(hwnd, WM_LBUTTONDOWN, LPARAM(0));
        super::pointer_capture::dispatch(hwnd, WM_CANCELMODE, LPARAM(0));
        super::pointer_capture::dispatch(hwnd, WM_LBUTTONUP, LPARAM(0));
        assert!(!window.state().has_pending_events());

        super::pointer_capture::dispatch(hwnd, WM_LBUTTONDOWN, LPARAM(0));
        window.state().clear_events();
        super::pointer_capture::dispatch(hwnd, WM_LBUTTONUP, LPARAM(0));
        assert!(!window.state().has_pending_events());

        super::pointer_capture::dispatch(hwnd, WM_LBUTTONDOWN, LPARAM(0));
        super::pointer_capture::dispatch(hwnd, WM_LBUTTONUP, LPARAM(0));
        assert!(window.state().has_pending_events());
    }
}

#[test]
fn queued_mascot_timer_messages_cannot_consume_a_replacement_deadline() {
    let _class_test = CLASS_TESTS.lock().unwrap();
    let class = WindowClass::register(current_instance().unwrap()).unwrap();
    let window = class
        .create_window(
            WindowCreation {
                title: "mascot deadline regression",
                extended_style: WINDOW_EX_STYLE::default(),
                style: WS_POPUP,
                x: 0,
                y: 0,
                width: 1,
                height: 1,
                owner: None,
            },
            Box::default(),
        )
        .unwrap();
    let hwnd = window.hwnd();
    let state = window.state();
    state.clear_events();
    let timer_message = WPARAM(0x4C4F_544D);
    let deadline = Instant::now() + Duration::from_secs(10);
    state
        .set_mascot_animation_deadline(hwnd, Some(deadline))
        .unwrap();
    super::timer_paint::dispatch_timer(hwnd, WM_TIMER, timer_message);
    assert_eq!(state.mascot_animation_deadline.get(), Some(deadline));
    assert!(!state.has_pending_events());

    state.set_mascot_animation_deadline(hwnd, None).unwrap();
    super::timer_paint::dispatch_timer(hwnd, WM_TIMER, timer_message);
    assert!(!state.has_pending_events());

    state
        .set_mascot_animation_deadline(hwnd, Some(Instant::now()))
        .unwrap();
    super::timer_paint::dispatch_timer(hwnd, WM_TIMER, timer_message);
    assert_eq!(state.mascot_animation_deadline.get(), None);
    assert!(state.has_pending_events());
    state.clear_events();
    super::timer_paint::dispatch_timer(hwnd, WM_TIMER, timer_message);
    assert!(!state.has_pending_events());
}
