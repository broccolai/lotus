use lotus_core::settings::{DockSettings, InterfaceFont};

use super::{SettingsAction, SettingsControl, SettingsKey, SettingsScene};

fn scene() -> SettingsScene {
    let mut scene = SettingsScene::new(96, DockSettings::default(), false).unwrap();
    scene.show_font_picker((0..40).map(|index| format!("Font {index:02}")).collect());
    scene
}

fn assert_visible_selection(scene: &SettingsScene) {
    let picker = scene.font_picker_state().unwrap();
    let selected = picker.selected_control().unwrap();
    assert!(
        picker
            .controls(scene)
            .iter()
            .any(|(control, _)| *control == selected)
    );
    if matches!(scene.focused(), Some(SettingsControl::FontRow(_))) {
        assert_eq!(scene.focused(), Some(selected));
    }
}

#[test]
fn wheel_scroll_keeps_keyboard_focus_and_enter_on_a_visible_font() {
    let mut scene = scene();
    scene.key(SettingsKey::Down);
    assert_eq!(scene.focused(), Some(SettingsControl::FontRow(0)));
    assert!(scene.scroll(1));
    assert_visible_selection(&scene);
    assert_eq!(scene.focused(), Some(SettingsControl::FontRow(3)));
    assert_eq!(scene.key(SettingsKey::Activate), SettingsAction::Changed);
    assert_eq!(
        scene.draft().interface_font,
        InterfaceFont::system("Font 01")
    );
}

#[test]
fn wheel_scroll_from_search_keeps_search_focus_and_a_visible_enter_target() {
    let mut scene = scene();
    assert!(scene.scroll(1));
    assert_eq!(scene.focused(), Some(SettingsControl::FontSearch));
    assert_visible_selection(&scene);
    assert_eq!(scene.key(SettingsKey::Activate), SettingsAction::Changed);
    assert_eq!(
        scene.draft().interface_font,
        InterfaceFont::system("Font 01")
    );
}

#[test]
fn scrollbar_drag_keeps_the_pending_font_in_the_visible_rows() {
    let mut scene = scene();
    scene.key(SettingsKey::Down);
    let picker = scene.font_picker_state().unwrap();
    let (track, _) = picker.scrollbar(&scene).unwrap();
    let bottom = i32::try_from(track.top + track.height).unwrap();
    assert!(scene.set_scrollbar_from_pointer(bottom, 0));
    assert_visible_selection(&scene);
    let selected = scene.font_picker_state().unwrap().selected_font().unwrap();
    assert_eq!(scene.key(SettingsKey::Activate), SettingsAction::Changed);
    assert_eq!(scene.draft().interface_font, selected);
}

#[test]
fn scrolling_back_keeps_the_nearest_visible_selection_without_editing_the_draft() {
    let mut scene = scene();
    scene.key(SettingsKey::Down);
    for _ in 0..5 {
        assert!(scene.scroll(1));
        assert_visible_selection(&scene);
    }
    for _ in 0..5 {
        assert!(scene.scroll(-1));
        assert_visible_selection(&scene);
    }
    assert!(!scene.is_dirty());
    assert!(!scene.scroll(-1));
}

#[test]
fn dpi_changes_clear_hover_and_repeated_notifications_preserve_it() {
    let mut scene = scene();
    scene.set_hovered(Some(SettingsControl::FontSearch));
    assert!(!scene.set_dpi(0));
    assert!(!scene.set_dpi(96));
    assert_eq!(scene.hovered(), Some(SettingsControl::FontSearch));
    assert!(scene.set_dpi(144));
    assert_eq!(scene.hovered(), None);
    assert_visible_selection(&scene);
}

#[test]
fn resizing_clears_hover_and_repeated_size_notifications_preserve_it() {
    let mut scene = scene();
    scene.set_hovered(Some(SettingsControl::FontSearch));
    assert!(scene.set_available_size(800, 600));
    assert_eq!(scene.hovered(), None);
    scene.set_hovered(Some(SettingsControl::FontSearch));
    assert!(!scene.set_available_size(800, 600));
    assert_eq!(scene.hovered(), Some(SettingsControl::FontSearch));
    assert_visible_selection(&scene);
}

#[test]
fn scrolling_at_a_boundary_preserves_hover_when_the_rows_do_not_move() {
    let mut scene = scene();
    scene.set_hovered(Some(SettingsControl::FontRow(0)));
    assert!(!scene.scroll(-1));
    assert_eq!(scene.hovered(), Some(SettingsControl::FontRow(0)));
}
