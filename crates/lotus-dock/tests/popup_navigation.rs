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
    assert!(popup.selected_action().is_none());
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

fn refreshed(
    previous: &DockPopup<u8>,
    indices: impl IntoIterator<Item = u64>,
) -> DockPopup<u8> {
    let mut scene = DockPopup::picker(
        96,
        previous.picker_style().unwrap(),
        indices
            .into_iter()
            .map(|index| PickerWindow {
                key: key(index),
                title: format!("Updated window {index}"),
                icon: Icon::Embedded(1),
                active: false,
            })
            .collect(),
    )
    .unwrap();
    scene.preserve_picker_state(previous);
    scene
}

#[test]
fn tracker_refresh_preserves_selection_and_viewport_by_window_key() {
    let mut popup = picker(WindowPickerStyle::Compact);
    for _ in 0..9 {
        popup.move_selection(true);
    }
    let first = popup.entries()[0].action.clone();
    let updated = refreshed(&popup, 1..10);
    assert_eq!(
        updated.selected_action(),
        Some(PopupAction::Activate(key(8)))
    );
    assert_eq!(updated.entries()[0].action, first);
}

#[test]
fn tracker_refresh_preserves_a_scrolled_view_without_keyboard_selection() {
    let mut popup = picker(WindowPickerStyle::Compact);
    popup.scroll(true);
    popup.scroll(true);
    let first = popup.entries()[0].action.clone();
    let updated = refreshed(&popup, [99].into_iter().chain(0..10));
    assert_eq!(updated.entries()[0].action, first);
}

#[test]
fn only_unchanged_target_positions_preserve_pointer_highlights() {
    let mut popup = picker(WindowPickerStyle::Compact);
    popup.pointer_move(100, 54);
    let updated = refreshed(&popup, 0..10);
    assert!(updated.entries()[1].highlighted);
    let reordered = refreshed(&popup, (0..10).rev());
    assert!(reordered.entries().iter().all(|entry| !entry.highlighted));
}

#[test]
fn a_reused_window_id_does_not_inherit_the_old_selection() {
    let mut popup = picker(WindowPickerStyle::Compact);
    popup.move_selection(true);
    popup.move_selection(true);
    let mut replacement = key(1);
    replacement.incarnation += 1;
    let mut updated = DockPopup::picker(
        96,
        WindowPickerStyle::Compact,
        vec![PickerWindow {
            key: replacement,
            title: "Different window".into(),
            icon: Icon::Embedded(0),
            active: false,
        }],
    )
    .unwrap();
    updated.preserve_picker_state(&popup);
    assert!(updated.entries().iter().all(|entry| !entry.highlighted));
    assert!(updated.selected_action().is_none());
}

#[test]
fn enter_uses_the_highlighted_row_after_pointer_motion() {
    let mut popup = picker(WindowPickerStyle::Compact);
    popup.pointer_move(100, 54);
    assert_eq!(popup.selected_action(), Some(PopupAction::Activate(key(1))));
    popup.move_selection(true);
    assert_eq!(popup.selected_action(), Some(PopupAction::Activate(key(2))));
}

#[test]
fn keyboard_navigation_after_scrolling_starts_in_the_visible_viewport() {
    let mut popup = picker(WindowPickerStyle::Compact);
    popup.scroll(true);
    popup.scroll(true);
    popup.move_selection(true);
    assert_eq!(popup.selected_action(), Some(PopupAction::Activate(key(2))));
}

#[test]
fn presentation_refresh_keeps_queued_pointer_and_keyboard_targets() {
    for style in [WindowPickerStyle::Compact, WindowPickerStyle::Thumbnails] {
        let mut popup = picker(style);
        for _ in 0..9 {
            popup.move_selection(true);
        }
        let old_actions = popup
            .entries()
            .into_iter()
            .map(|entry| {
                let x = i32::try_from(entry.bounds.min_x() + 2).unwrap();
                let y = i32::try_from(entry.bounds.min_y() + 2).unwrap();
                (x, y, popup.pointer_action(x, y))
            })
            .collect::<Vec<_>>();
        let mut updated = refreshed(&popup, 0..10);
        assert!(updated.preserve_picker_state(&popup));
        assert_eq!(updated.desired_size(), popup.desired_size());
        assert_eq!(updated.selected_action(), popup.selected_action());
        for (x, y, action) in old_actions {
            assert_eq!(updated.pointer_action(x, y), action);
        }
        let close = updated.entries()[0].close.unwrap();
        let x = i32::try_from(close.min_x() + 1).unwrap();
        let y = i32::try_from(close.min_y() + 1).unwrap();
        assert_eq!(updated.pointer_action(x, y), popup.pointer_action(x, y));
    }
}

#[test]
fn changes_outside_the_visible_picker_still_invalidate_queued_input() {
    let popup = picker(WindowPickerStyle::Compact);
    // The first six rows and native dimensions stay identical, but keyboard
    // navigation can reach these changed targets in the same drained batch.
    for indices in [
        (0..9).chain([99]).collect::<Vec<_>>(),
        (0..9).collect(),
        (0..10).chain([99]).collect(),
        (0..6).chain((6..10).rev()).collect(),
    ] {
        let mut updated = refreshed(&popup, indices);
        assert_eq!(updated.desired_size(), popup.desired_size());
        assert!(!updated.preserve_picker_state(&popup));
    }
    let mut reused = picker(WindowPickerStyle::Compact);
    let windows = (0..10)
        .map(|index| {
            let mut window = key(index);
            if index == 9 {
                window.incarnation += 1;
            }
            PickerWindow {
                key: window,
                title: String::new(),
                icon: Icon::Embedded(0),
                active: false,
            }
        })
        .collect();
    let mut replacement =
        DockPopup::picker(96, WindowPickerStyle::Compact, windows).unwrap();
    assert!(!replacement.preserve_picker_state(&reused));
    // Hover remains attached to its original row for presentation-only updates.
    reused.pointer_move(100, 54);
    let mut presentation = refreshed(&reused, 0..10);
    assert!(presentation.preserve_picker_state(&reused));
    assert!(presentation.entries()[1].highlighted);
}

#[test]
fn picker_style_or_dpi_changes_invalidate_old_coordinates() {
    let original = picker(WindowPickerStyle::Compact);
    let mut restyled = picker(WindowPickerStyle::Thumbnails);
    assert!(!restyled.preserve_picker_state(&original));
    let mut rescaled = picker(WindowPickerStyle::Compact);
    assert!(rescaled.set_dpi(192));
    assert!(!rescaled.preserve_picker_state(&original));
}
