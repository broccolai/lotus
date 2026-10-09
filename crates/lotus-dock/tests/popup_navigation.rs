use lotus_core::settings::WindowPickerStyle;
use lotus_core::window::{TrackedWindowKey, WindowId};
use lotus_dock::popup::{DockPopup, PickerWindow, PopupAction};
use lotus_ui::icon::Icon;

fn key(index: u64) -> TrackedWindowKey {
    TrackedWindowKey {
        id: WindowId::new(index + 1),
        process_id: 100,
        incarnation: 1,
    }
}

fn picker(style: WindowPickerStyle) -> DockPopup<u8> {
    DockPopup::picker(
        96,
        style,
        (0..10)
            .map(|index| PickerWindow {
                key: key(index),
                title: format!("Window {index}"),
                icon: Icon::Embedded(0),
                active: false,
            })
            .collect(),
    )
    .unwrap()
}

#[test]
fn clicks_and_close_buttons_address_the_displayed_window_after_scrolling() {
    for style in [WindowPickerStyle::Compact, WindowPickerStyle::Thumbnails] {
        let mut popup = picker(style);
        assert!(popup.scroll(true));
        assert!(popup.scroll(true));
        for entry in popup.entries() {
            let x = i32::try_from(entry.bounds.min_x() + entry.bounds.width() / 2).unwrap();
            let y = i32::try_from(entry.bounds.min_y() + 2).unwrap();
            assert_eq!(popup.pointer_action(x, y), Some(entry.action.clone()));
            let PopupAction::Activate(window) = entry.action else {
                panic!("expected a window entry");
            };
            let close = entry.close.unwrap();
            let x = i32::try_from(close.min_x() + 1).unwrap();
            let y = i32::try_from(close.min_y() + 1).unwrap();
            assert_eq!(
                popup.pointer_action(x, y),
                Some(PopupAction::CloseWindow(window))
            );
        }
    }
}

#[test]
fn keyboard_navigation_reaches_every_window_and_wraps_in_both_directions() {
    for style in [WindowPickerStyle::Compact, WindowPickerStyle::Thumbnails] {
        let mut popup = picker(style);
        for index in 0..10 {
            assert!(popup.move_selection(true));
            assert_eq!(
                popup.selected_action(),
                Some(PopupAction::Activate(key(index)))
            );
            assert_eq!(
                popup
                    .entries()
                    .iter()
                    .filter(|entry| entry.highlighted)
                    .count(),
                1
            );
        }
        popup.move_selection(true);
        assert_eq!(popup.selected_action(), Some(PopupAction::Activate(key(0))));
        for index in (0..10).rev() {
            popup.move_selection(false);
            assert_eq!(
                popup.selected_action(),
                Some(PopupAction::Activate(key(index)))
            );
        }
    }
}

#[test]
fn first_reverse_selection_starts_at_the_last_window() {
    let mut popup = picker(WindowPickerStyle::Thumbnails);
    popup.move_selection(false);
    assert_eq!(popup.selected_action(), Some(PopupAction::Activate(key(9))));
}

#[test]
fn pointer_motion_invalidates_a_cleared_keyboard_highlight() {
    let mut popup = picker(WindowPickerStyle::Compact);
    popup.move_selection(true);
    assert!(popup.pointer_move(-1, -1));
    assert!(popup.entries().iter().all(|entry| !entry.highlighted));
}

#[test]
fn scrolling_clears_old_hover_and_defaults_to_the_first_visible_window() {
    let mut popup = picker(WindowPickerStyle::Compact);
    popup.pointer_move(8, 54);
    assert!(popup.entries()[1].highlighted);
    popup.scroll(true);
    assert!(popup.entries().iter().all(|entry| !entry.highlighted));
    assert_eq!(popup.selected_action(), Some(PopupAction::Activate(key(1))));
}

#[test]
fn power_actions_require_an_explicit_selection() {
    let popup = DockPopup::<u8>::power(96).unwrap();
    assert!(popup.selected_action().is_none());
}

#[test]
fn navigation_arrows_scroll_without_activating_the_window_beneath_them() {
    for style in [WindowPickerStyle::Compact, WindowPickerStyle::Thumbnails] {
        let mut popup = picker(style);
        let size = popup.desired_size();
        let next_x = i32::try_from(size.width() - 16).unwrap();
        let y = i32::try_from(size.height() / 2).unwrap();
        assert!(popup.pointer_action(next_x, y).is_none());
        assert!(popup.pointer_scroll(next_x, y));
        assert_eq!(popup.entries()[0].action, PopupAction::Activate(key(1)));
        assert!(popup.pointer_action(16, y).is_none());
        assert!(popup.pointer_scroll(16, y));
        assert_eq!(popup.entries()[0].action, PopupAction::Activate(key(0)));
        assert!(!popup.pointer_scroll(-1, y));
    }
}
