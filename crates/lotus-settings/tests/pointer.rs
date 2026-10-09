use lotus_core::settings::DockSettings;
use lotus_settings::scene::{
    SettingsAction, SettingsApplicationRecord, SettingsControl, SettingsPointerCapture,
    SettingsScene,
};

fn record(id: &str) -> SettingsApplicationRecord {
    SettingsApplicationRecord {
        id: id.into(),
        name: id.into(),
        icon: None,
        app_user_model_id: None,
        match_executables: Vec::new(),
        customized: false,
        missing_icon: false,
    }
}

fn scene() -> SettingsScene {
    let mut scene = SettingsScene::new(96, DockSettings::default(), false).unwrap();
    scene.set_applications(vec![record("alpha"), record("beta")]);
    scene.open_application_manager("beta");
    scene
}

fn press_icon(scene: &mut SettingsScene) -> (SettingsPointerCapture, u32, u32) {
    let bounds = scene
        .layout()
        .bounds(SettingsControl::ChooseApplicationIcon(1))
        .unwrap();
    let (x, y) = (bounds.left + 1, bounds.top + 1);
    scene.pointer_move(x, y);
    (scene.capture_pointer(x, y).unwrap(), x, y)
}

#[test]
fn held_click_cannot_activate_a_replacement_application() {
    let mut scene = scene();
    let (capture, x, y) = press_icon(&mut scene);
    scene.set_applications(vec![record("alpha"), record("gamma")]);
    // Hover makes the replacement row's icon button visible at the same position.
    scene.pointer_move(x, y);
    assert_eq!(
        scene.hit_test(x, y),
        Some(SettingsControl::ChooseApplicationIcon(1))
    );
    assert_eq!(scene.release_pointer(capture, x, y), SettingsAction::None);
}

#[test]
fn held_click_survives_visual_refresh_for_the_same_application() {
    let mut scene = scene();
    let (capture, x, y) = press_icon(&mut scene);
    let mut beta = record("BETA");
    beta.name = "Revised display name".into();
    scene.set_applications(vec![record("alpha"), beta]);
    assert_eq!(
        scene.release_pointer(capture, x, y),
        SettingsAction::ChooseApplicationIcon("BETA".into())
    );
}

#[test]
fn layout_changes_cancel_a_click_even_if_it_still_overlaps_the_control() {
    let mut scene = scene();
    let (capture, x, y) = press_icon(&mut scene);
    scene.set_dpi(95);
    assert_eq!(
        scene.hit_test(x, y),
        Some(SettingsControl::ChooseApplicationIcon(1))
    );
    assert_eq!(scene.release_pointer(capture, x, y), SettingsAction::None);
}

fn first_font_row(scene: &SettingsScene) -> (u32, u32) {
    let viewport = scene.layout().content_viewport;
    // The picker is centered in the content viewport and its first row starts at 152 DIP.
    let x = viewport.left + (viewport.width - 512) / 2 + 25;
    let y = viewport.top + (viewport.height - 504) / 2 + 153;
    assert_eq!(scene.hit_test(x, y), Some(SettingsControl::FontRow(0)));
    (x, y)
}

#[test]
fn refreshed_font_catalog_cannot_redirect_a_held_click() {
    let mut scene = scene();
    scene.show_font_picker(vec!["Alpha Font".into()]);
    let (x, first_y) = first_font_row(&scene);
    let y = first_y + 80;
    assert_eq!(scene.hit_test(x, y), Some(SettingsControl::FontRow(2)));
    let capture = scene.capture_pointer(x, y).unwrap();
    scene.show_font_picker(vec!["Beta Font".into()]);
    assert_eq!(scene.release_pointer(capture, x, y), SettingsAction::None);
    assert!(scene.font_picker_open());
}

#[test]
fn font_row_clicks_and_backdrop_dismissal_keep_working() {
    let mut scene = scene();
    scene.show_font_picker(vec!["Alpha Font".into()]);
    let (x, first_y) = first_font_row(&scene);
    let y = first_y + 80;
    let capture = scene.capture_pointer(x, y).unwrap();
    assert_eq!(
        scene.release_pointer(capture, x, y),
        SettingsAction::Changed
    );
    assert_eq!(scene.draft().interface_font.label(), "Alpha Font");
    scene.show_font_picker(Vec::new());
    let capture = scene.capture_pointer(0, 0).unwrap();
    assert_eq!(
        scene.release_pointer(capture, 0, 0),
        SettingsAction::RefreshPresentation
    );
    assert!(!scene.font_picker_open());
}

#[test]
fn a_new_update_offer_cancels_a_held_install_click() {
    let mut scene = scene();
    scene.show_update_prompt("2.0.0".into(), "", false);
    let bounds = scene
        .layout()
        .bounds(SettingsControl::AcceptUpdate)
        .unwrap();
    let (x, y) = (bounds.left + 1, bounds.top + 1);
    let capture = scene.capture_pointer(x, y).unwrap();
    scene.show_update_prompt("2.1.0".into(), "", false);
    assert_eq!(scene.hit_test(x, y), Some(SettingsControl::AcceptUpdate));
    assert_eq!(scene.release_pointer(capture, x, y), SettingsAction::None);
}
