use lotus_core::settings::DockSettings;
use lotus_settings::scene::{
    SettingsAction, SettingsApplicationRecord, SettingsControl, SettingsKey, SettingsScene,
};

fn record(id: &str, name: &str) -> SettingsApplicationRecord {
    SettingsApplicationRecord {
        id: id.into(),
        name: name.into(),
        icon: None,
        app_user_model_id: None,
        match_executables: Vec::new(),
        customized: false,
        missing_icon: false,
    }
}

fn scene() -> SettingsScene {
    let mut scene = SettingsScene::new(96, DockSettings::default(), false).unwrap();
    scene.set_applications(vec![record("alpha", "Alpha"), record("beta", "Beta")]);
    assert!(scene.open_application_manager("beta"));
    scene
}

fn choose_icon(scene: &mut SettingsScene, index: usize) {
    let bounds = scene
        .layout()
        .bounds(SettingsControl::ChooseApplicationIcon(index))
        .unwrap();
    assert!(matches!(
        scene.pointer_activate(bounds.left + 1, bounds.top + 1),
        SettingsAction::ChooseApplicationIcon(_)
    ));
}

#[test]
fn catalog_reordering_keeps_icon_actions_on_the_same_application() {
    let mut scene = scene();
    choose_icon(&mut scene, 1);
    scene.set_applications(vec![
        record("beta", "Beta revised"),
        record("alpha", "Alpha"),
    ]);
    assert_eq!(
        scene.focused(),
        Some(SettingsControl::ChooseApplicationIcon(0))
    );
    assert_eq!(scene.selected_application().unwrap().id, "beta");
    assert_eq!(
        scene.key(SettingsKey::Activate),
        SettingsAction::ChooseApplicationIcon("beta".into())
    );
}

#[test]
fn removed_applications_clear_selection_and_dangerous_focus() {
    let mut scene = scene();
    choose_icon(&mut scene, 1);
    scene.set_applications(vec![record("alpha", "Alpha"), record("gamma", "Gamma")]);
    assert_eq!(scene.selected_application(), None);
    assert_eq!(scene.focused(), Some(SettingsControl::ApplicationSearch));
    assert!(!matches!(
        scene.key(SettingsKey::Activate),
        SettingsAction::ChooseApplicationIcon(_)
    ));
}

#[test]
fn filtering_cannot_activate_a_hidden_application() {
    let mut scene = scene();
    choose_icon(&mut scene, 1);
    assert!(scene.set_application_query("Alpha"));
    assert_eq!(scene.hovered(), None);
    assert_eq!(scene.focused(), Some(SettingsControl::ApplicationSearch));
    assert!(!scene.select_application(1));
    assert!(!matches!(
        scene.key(SettingsKey::Activate),
        SettingsAction::ChooseApplicationIcon(_)
    ));
}

#[test]
fn presentation_refresh_keeps_hover_but_reordering_drops_it() {
    let mut scene = scene();
    let bounds = scene
        .layout()
        .bounds(SettingsControl::ApplicationRow(0))
        .unwrap();
    scene.pointer_move(bounds.left + 1, bounds.top + 1);
    assert_eq!(scene.hovered(), Some(SettingsControl::ApplicationRow(0)));
    scene.set_applications(vec![
        record("alpha", "Alpha revised"),
        record("beta", "Beta"),
    ]);
    assert_eq!(scene.hovered(), Some(SettingsControl::ApplicationRow(0)));
    scene.set_applications(vec![
        record("beta", "Beta"),
        record("alpha", "Alpha revised"),
    ]);
    assert_eq!(scene.hovered(), None);
}

#[test]
fn presentation_refresh_does_not_jump_back_to_the_first_application() {
    let mut scene = SettingsScene::new(96, DockSettings::default(), false).unwrap();
    let records = (0..30)
        .map(|index| record(&format!("app-{index}"), &format!("Application {index}")))
        .collect::<Vec<_>>();
    scene.set_applications(records.clone());
    assert!(scene.open_application_manager("app-20"));
    let previous_scroll = scene.layout().content_scroll_offset;
    assert!(previous_scroll > 0);
    let mut refreshed = records;
    refreshed[0].name = "Revised application".into();
    scene.set_applications(refreshed);
    assert_eq!(scene.layout().content_scroll_offset, previous_scroll);
    assert_eq!(scene.selected_application().unwrap().id, "app-20");
}

#[test]
fn application_queries_fold_non_ascii_case() {
    let mut scene = SettingsScene::new(96, DockSettings::default(), false).unwrap();
    scene.set_applications(vec![record("test", "Åpplication")]);
    scene.open_application_manager("test");
    scene.set_application_query("åpp");
    assert!(
        scene
            .layout()
            .bounds(SettingsControl::ApplicationRow(0))
            .is_some()
    );
}

#[test]
fn update_prompt_restores_the_remapped_application_action() {
    let mut scene = scene();
    choose_icon(&mut scene, 1);
    assert!(scene.show_update_prompt("2.0.0".into(), "", false));
    scene.set_applications(vec![
        record("beta", "Beta revised"),
        record("alpha", "Alpha"),
    ]);
    assert!(scene.dismiss_update_prompt());
    assert_eq!(
        scene.focused(),
        Some(SettingsControl::ChooseApplicationIcon(0))
    );
    assert_eq!(
        scene.key(SettingsKey::Activate),
        SettingsAction::ChooseApplicationIcon("beta".into())
    );
}

#[test]
fn removed_icon_overrides_drop_the_reset_action_without_losing_the_application() {
    let mut scene = scene();
    let mut beta = record("beta", "Beta");
    beta.customized = true;
    scene.set_applications(vec![record("alpha", "Alpha"), beta]);
    let bounds = scene
        .layout()
        .bounds(SettingsControl::ResetApplicationIcon(1))
        .unwrap();
    assert_eq!(
        scene.pointer_activate(bounds.left + 1, bounds.top + 1),
        SettingsAction::ResetApplicationIcon("beta".into())
    );
    scene.set_applications(vec![record("alpha", "Alpha"), record("beta", "Beta")]);
    assert_eq!(scene.focused(), Some(SettingsControl::ApplicationRow(1)));
    assert_eq!(scene.selected_application().unwrap().id, "beta");
    assert!(!matches!(
        scene.key(SettingsKey::Activate),
        SettingsAction::ResetApplicationIcon(_)
    ));
}
