use lotus_core::application::{
    ApplicationKey, ApplicationPresentationIcon, LaunchSpec, RegisteredApplication,
};
use lotus_core::dock::DockItem;
use lotus_core::settings::{ApplicationIconOverride, DockSettings};
use lotus_settings::scene::{
    SettingsAction, SettingsApplicationRecord, SettingsControl, SettingsKey, SettingsScene,
};
use lotus_ui::icon::RasterIcon;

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

fn override_for(id: &str, registered_id: &str) -> ApplicationIconOverride {
    ApplicationIconOverride {
        id: id.into(),
        app_user_model_id: Some(registered_id.into()),
        match_executables: vec!["browser.exe".into()],
        image_path: "custom.png".into(),
        ..Default::default()
    }
}

#[test]
fn registered_rows_keep_catalog_identity_when_the_override_uses_an_old_id() {
    let application = RegisteredApplication {
        key: ApplicationKey::Registered("Browser.Profile".into()),
        id: "catalog-browser".into(),
        name: "Browser".into(),
        launch: LaunchSpec::new("browser.exe", None).unwrap(),
        launch_aliases: Vec::new(),
        icon_source: "browser.exe".into(),
        app_user_model_id: Some("Browser.Profile".into()),
        canonical_executables: vec!["browser.exe".into()],
        executable_aliases: vec!["browser.exe".into()],
        provider_keys: Vec::new(),
        is_host_app: false,
    };
    let settings = DockSettings {
        application_icon_overrides: vec![override_for("legacy-browser", "Browser.Profile")],
        ..Default::default()
    };
    let row = SettingsApplicationRecord::from_registered(&application, &settings);
    assert_eq!(row.id, application.id);
    assert!(row.customized);
    assert!(
        row.application_identity()
            .match_strength(&application.application_identity())
            .is_match()
    );
}

#[test]
fn resetting_a_canonical_row_removes_its_legacy_override_only() {
    let settings = DockSettings {
        application_icon_overrides: vec![
            override_for("legacy-browser", "Browser.Profile"),
            override_for("other-profile", "Browser.Other"),
        ],
        ..Default::default()
    };
    let mut scene = SettingsScene::new(96, settings, false).unwrap();
    let mut row = record("catalog-browser", "Browser");
    row.app_user_model_id = Some("Browser.Profile".into());
    row.match_executables = vec!["browser.exe".into()];
    row.customized = true;
    scene.set_applications(vec![row]);
    scene.reset_application_icon_override("catalog-browser");
    assert_eq!(scene.draft().application_icon_overrides.len(), 1);
    assert_eq!(
        scene.draft().application_icon_overrides[0].id,
        "other-profile"
    );
}

#[test]
fn changing_an_icon_through_a_new_row_id_preserves_saved_identity_and_extensions() {
    let mut old = override_for("legacy-browser", "Browser.Profile");
    old.extra_fields
        .insert("futureField".into(), "retained".into());
    let settings = DockSettings {
        application_icon_overrides: vec![old.clone()],
        ..Default::default()
    };
    let mut scene = SettingsScene::new(96, settings, false).unwrap();
    let mut replacement = override_for("catalog-browser", "Browser.Profile");
    replacement.image_path = "new.png".into();
    scene.set_application_icon_override(replacement);
    let overrides = &scene.draft().application_icon_overrides;
    assert_eq!(overrides.len(), 1);
    assert_eq!(overrides[0].id, old.id);
    assert_eq!(overrides[0].image_path, "new.png");
    assert_eq!(overrides[0].extra_fields, old.extra_fields);
}

#[test]
fn dock_rows_use_dock_identity_and_exclude_shared_host_aliases() {
    let mut item = DockItem {
        application_key: ApplicationKey::Registered("Browser.Profile".into()),
        id: "dock-browser".into(),
        display_name: "Browser".into(),
        launch_target: "browser.exe".into(),
        arguments: None,
        executable_path: r"C:\Apps\Browser.exe".into(),
        icon_source: "browser.exe".into(),
        presentation_icon: ApplicationPresentationIcon::Source("browser.exe".into()),
        app_user_model_id: Some("Browser.Profile".into()),
        is_pinned: true,
        pin_eligible: true,
        pin_source: None,
        windows: Vec::new(),
    };
    let settings = DockSettings {
        application_icon_overrides: vec![override_for("legacy-browser", "Browser.Profile")],
        ..Default::default()
    };
    let row = SettingsApplicationRecord::from_dock(&item, &settings);
    assert_eq!(row.id, item.id);
    assert_eq!(row.match_executables, ["browser.exe"]);
    assert!(row.customized);
    item.executable_path = r"C:\Windows\System32\ApplicationFrameHost.exe".into();
    assert_eq!(
        SettingsApplicationRecord::from_dock(&item, &settings).match_executables,
        Vec::<String>::new()
    );
}

fn scene() -> SettingsScene {
    let mut scene = SettingsScene::new(96, DockSettings::default(), false).unwrap();
    scene.set_applications(vec![record("alpha", "Alpha"), record("beta", "Beta")]);
    assert!(scene.open_application_manager("beta"));
    scene
}

fn preview_scene() -> SettingsScene {
    let mut scene = SettingsScene::new(96, DockSettings::default(), false).unwrap();
    scene.set_applications(
        (0..1000)
            .map(|index| record(&format!("app-{index:04}"), &format!("App {index:04}")))
            .collect(),
    );
    scene.open_application_manager("app-0000");
    scene
}

fn preview(id: &str) -> RasterIcon {
    RasterIcon::new(id.into(), 1, 1, vec![0, 0, 0, 255]).unwrap()
}

#[test]
fn previews_include_visible_rows_and_an_offscreen_selection_only() {
    let mut scene = preview_scene();
    assert!(scene.select_application(999));
    let ids = scene.application_preview_ids();
    assert!(ids.len() < 20);
    assert!(ids.iter().any(|id| id == "app-0000"));
    assert!(ids.iter().any(|id| id == "app-0999"));
    assert!(!ids.iter().any(|id| id == "app-0500"));
    scene.set_application_query("App 0500");
    assert_eq!(scene.application_preview_ids(), ["app-0500"]);
}

#[test]
fn scrolling_a_large_catalog_retires_rasters_outside_the_current_preview_scope() {
    let mut scene = preview_scene();
    let initial = scene.application_preview_ids();
    for _ in 0..100 {
        let ids = scene.application_preview_ids();
        scene.retain_application_icons(&ids);
        for id in &ids {
            scene.set_application_icon(id, preview(id));
        }
        let retained = scene
            .applications()
            .iter()
            .filter(|application| application.icon.is_some())
            .map(|application| application.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(retained.len(), ids.len());
        assert!(retained.iter().all(|id| ids.contains(id)));
        assert!(retained.len() < 20);
        assert!(scene.scroll(1));
    }
    assert_ne!(scene.application_preview_ids(), initial);
    assert!(scene.retain_application_icons(&[]));
    assert!(
        scene
            .applications()
            .iter()
            .all(|application| application.icon.is_none())
    );
    assert!(!scene.retain_application_icons(&[]));
}

#[test]
fn leaving_the_apps_page_releases_previews_even_with_a_retained_selection() {
    let mut scene = preview_scene();
    for id in scene.application_preview_ids() {
        scene.set_application_icon(&id, preview(&id));
    }
    let general = scene
        .layout()
        .bounds(SettingsControl::Navigate(
            lotus_settings::scene::SettingsPage::General,
        ))
        .unwrap();
    assert_eq!(
        scene.pointer_activate(general.left + 1, general.top + 1),
        SettingsAction::Changed
    );
    assert!(scene.selected_application().is_some());
    let ids = scene.application_preview_ids();
    assert_eq!(ids, Vec::<String>::new());
    assert!(scene.retain_application_icons(&ids));
    assert!(
        scene
            .applications()
            .iter()
            .all(|application| application.icon.is_none())
    );
}

#[test]
fn retaining_row_icons_matches_identity_without_rewriting_application_metadata() {
    let mut scene = scene();
    scene.set_application_icon("alpha", preview("alpha"));
    scene.set_application_icon("beta", preview("beta"));
    let alpha = scene.applications()[0].clone();
    assert!(scene.retain_application_icons(&["ALPHA".into()]));
    assert_eq!(scene.applications()[0], alpha);
    assert!(scene.applications()[1].icon.is_none());
    assert_eq!(scene.selected_application().unwrap().id, "beta");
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
