use lotus_core::settings::WindowPickerStyle;
use lotus_core::window::{TrackedWindowKey, WindowId};
use lotus_dock::popup::{DockPopup, PickerWindow, PopupAction};
use lotus_ui::icon::Icon;

#[test]
fn vertical_menus_hit_the_same_rows_the_keyboard_selects() {
    for (mut menu, count) in [
        DockPopup::<()>::system(144).unwrap(),
        DockPopup::power(144).unwrap(),
        DockPopup::file_location(144, "file".into()).unwrap(),
        DockPopup::app(144, "app".into(), [].into(), false, true, false).unwrap(),
    ]
    .into_iter()
    .zip([3, 5, 1, 3])
    {
        let entries = menu.entries();
        assert_eq!(entries.len(), count);
        for entry in &entries {
            assert!(menu.move_selection(true));
            assert_eq!(menu.selected_action().as_ref(), Some(&entry.action));
            let x = i32::try_from(entry.bounds.min_x()).unwrap() + 1;
            let y = i32::try_from(entry.bounds.min_y()).unwrap() + 1;
            assert_eq!(menu.pointer_action(x, y).as_ref(), Some(&entry.action));
            assert!(entry.bounds.max_y() <= menu.desired_size().height());
        }
        assert_eq!(menu.pointer_action(-1, 0), None);
    }
}

#[test]
fn scrolled_picker_distinguishes_close_from_activation() {
    for style in [WindowPickerStyle::Compact, WindowPickerStyle::Thumbnails] {
        let windows = (1..=8)
            .map(|id| PickerWindow {
                key: TrackedWindowKey {
                    id: WindowId::new(id),
                    process_id: 1,
                    incarnation: 1,
                },
                title: id.to_string(),
                icon: Icon::Embedded(()),
                active: false,
            })
            .collect();
        let mut picker = DockPopup::picker(96, style, windows).unwrap();
        assert!(picker.scroll(true));
        let row = &picker.entries()[0];
        let PopupAction::Activate(key) = row.action else {
            panic!("expected a picker row")
        };
        assert_ne!(key.id, WindowId::new(1));
        assert_eq!(
            picker.pointer_action(6, 6),
            Some(PopupAction::Activate(key))
        );
        let close = row.close.unwrap();
        let x = i32::try_from(close.min_x()).unwrap() + 1;
        let y = i32::try_from(close.min_y()).unwrap() + 1;
        assert!(picker.pointer_move(x, y));
        assert!(picker.entries()[0].close_highlighted);
        assert_eq!(
            picker.pointer_action(x, y),
            Some(PopupAction::CloseWindow(key))
        );
    }
}
