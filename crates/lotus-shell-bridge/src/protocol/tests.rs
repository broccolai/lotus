use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
};
use windows::core::w;

use super::{
    acknowledge, clear_configuration, configuration_acknowledged, configuration_anchor,
    encode_anchor, prepare_configuration,
};

struct TestWindow(HWND);

impl TestWindow {
    fn create() -> Self {
        Self(
            unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    w!("shell bridge protocol regression"),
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
            .unwrap(),
        )
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

#[test]
fn worker_observes_acknowledgement_without_the_ui_message_queue() {
    let owner = TestWindow::create();
    assert!(prepare_configuration(owner.0, encode_anchor(-1920, 42), 17));
    let address = owner.0.0.addr();
    std::thread::spawn(move || {
        let window = HWND(address as *mut _);
        assert_eq!(
            configuration_anchor(WPARAM(address), LPARAM(17)),
            Some((-1920, 42))
        );
        assert!(!configuration_acknowledged(window, 17));
        acknowledge(WPARAM(address), LPARAM(17), true);
        assert!(configuration_acknowledged(window, 17));
    })
    .join()
    .unwrap();
    clear_configuration(owner.0, 17);
}

#[test]
fn stale_callbacks_and_cleanup_cannot_complete_a_new_request() {
    let owner = TestWindow::create();
    let address = WPARAM(owner.0.0.addr());
    assert!(prepare_configuration(owner.0, encode_anchor(10, 20), 1));
    assert!(prepare_configuration(owner.0, encode_anchor(0, 0), 2));
    assert_eq!(configuration_anchor(address, LPARAM(1)), None);
    acknowledge(address, LPARAM(1), true);
    clear_configuration(owner.0, 1);
    assert!(!configuration_acknowledged(owner.0, 2));
    assert_eq!(configuration_anchor(address, LPARAM(2)), Some((0, 0)));
    acknowledge(address, LPARAM(2), false);
    assert!(!configuration_acknowledged(owner.0, 2));
    acknowledge(address, LPARAM(2), true);
    assert!(configuration_acknowledged(owner.0, 2));
    clear_configuration(owner.0, 2);
    assert!(!configuration_acknowledged(owner.0, 2));
    assert_eq!(configuration_anchor(address, LPARAM(2)), None);
}
