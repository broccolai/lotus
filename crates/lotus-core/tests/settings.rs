use lotus_core::settings::{
    ApplicationIconOverride, DockSettings, SettingsLoadSource, SettingsStore,
    decode_settings, merge_application_icon_overrides,
};
use serde_json::json;

#[test]
fn compatibility_preserves_unknown_objects_and_dictionary_keys() {
    let settings = decode_settings(
        r#"{
            "ICONSize": 48,
            "applicationNameOverrides": {"Name": "My application"},
            "metadata": {"NAME": "Keep spelling", "pinnedApps": null},
            "pinnedApps": [{
                "ID": "app", "NAME": "App", "LAUNCHTARGET": "app.exe",
                "metadata": {"IMAGEPATH": "Keep spelling"}
            }]
        }"#,
    )
    .expect("compatible settings should decode");

    assert_eq!(settings.icon_size, 48);
    assert_eq!(
        settings.application_name_overrides["Name"],
        "My application"
    );
    assert_eq!(
        settings.extra_fields["metadata"],
        json!({"NAME": "Keep spelling", "pinnedApps": null})
    );
    assert_eq!(
        settings.pinned_apps[0].extra_fields["metadata"],
        json!({"IMAGEPATH": "Keep spelling"})
    );
}

#[test]
fn auto_hide_accepts_legacy_property_casing() {
    let settings = decode_settings(r#"{"AUTOHIDEDOCK":true}"#)
        .expect("legacy property casing should decode");
    assert!(settings.auto_hide_dock);
    assert!(!settings.extra_fields.contains_key("AUTOHIDEDOCK"));
}

#[test]
fn json_compatibility_preserves_comment_syntax_inside_strings() {
    let source = "\u{feff}".to_owned()
        + r##"{
                // Legacy preferences allow comments and trailing commas.
                "backgroundColor": "#123456",
                "metadata": "https://example.test/a/*b*/?q=//c",
                "pinnedApps": null,
            }"##;
    let settings = decode_settings(&source).expect("commented settings should decode");
    assert_eq!(settings.background_color, "#123456");
    assert_eq!(
        settings.extra_fields["metadata"],
        json!("https://example.test/a/*b*/?q=//c")
    );
    assert_eq!(settings.pinned_apps, []);
}

#[test]
fn normalization_recovers_non_finite_opacity() {
    for opacity in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let settings = DockSettings {
            background_opacity: opacity,
            ..DockSettings::default()
        }
        .normalized();
        assert!(settings.background_opacity.is_finite());
        assert!((0.08..=0.95).contains(&settings.background_opacity));
        let encoded = serde_json::to_string(&settings).expect("settings should encode");
        assert_eq!(
            decode_settings(&encoded).expect("saved settings should reload"),
            settings
        );
    }
}

fn icon(id: &str, path: &str) -> ApplicationIconOverride {
    ApplicationIconOverride {
        id: id.into(),
        image_path: path.into(),
        ..ApplicationIconOverride::default()
    }
}

#[test]
fn unchanged_draft_respects_concurrent_icon_deletion() {
    let baseline = vec![icon("app", "original.png")];
    assert_eq!(
        merge_application_icon_overrides(&baseline, &baseline, &[]),
        []
    );
}

#[test]
fn edited_draft_keeps_user_choice_and_learned_aliases() {
    let baseline = vec![icon("app", "original.png")];
    let draft = vec![icon("app", "chosen.png")];
    let mut live = icon("APP", "original.png");
    live.match_executables.push("learned.exe".into());
    let merged = merge_application_icon_overrides(&baseline, &draft, &[live]);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].image_path, "chosen.png");
    assert_eq!(merged[0].match_executables, ["learned.exe"]);
}

#[test]
fn draft_deletion_wins_over_live_alias_changes_and_keeps_new_icons() {
    let baseline = vec![icon("app", "original.png")];
    let mut live = baseline[0].clone();
    live.match_executables.push("learned.exe".into());
    let new = icon("new", "new.png");
    assert_eq!(
        merge_application_icon_overrides(&baseline, &[], &[live, new.clone()]),
        [new]
    );
}

struct TestDirectory(std::path::PathBuf);

impl TestDirectory {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "lotus-settings-test-{}-{serial}",
            std::process::id()
        ));
        std::fs::create_dir(&directory).expect("test directory should be unique");
        Self(directory)
    }

    fn store(&self) -> SettingsStore {
        SettingsStore::new(&self.0)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn invalid_settings_are_backed_up_before_recovery() {
    let directory = TestDirectory::new();
    let store = directory.store();
    let invalid = b"{truncated settings";
    std::fs::write(store.settings_path(), invalid).expect("fixture should write");
    let loaded = store.load().expect("invalid settings should recover");
    let SettingsLoadSource::RecoveredInvalid { backup_path, .. } = loaded.source else {
        panic!("invalid settings should report recovery");
    };
    assert_eq!(
        std::fs::read(backup_path).expect("backup should exist"),
        invalid
    );
    assert_eq!(loaded.settings, DockSettings::default().normalized());
    assert_eq!(
        store
            .load()
            .expect("recovered settings should reload")
            .settings,
        loaded.settings
    );
}

#[test]
fn legacy_settings_migrate_once_and_preserve_original_bytes() {
    let directory = TestDirectory::new();
    let store = directory.store();
    let original = b"{\"iconSize\":64,\"metadata\":{\"NAME\":\"Keep\"}}";
    std::fs::write(store.settings_path(), original).expect("fixture should write");
    let loaded = store.load().expect("legacy settings should migrate");
    let SettingsLoadSource::Migrated {
        backup_path,
        from_version,
        to_version,
    } = loaded.source
    else {
        panic!("legacy settings should report migration");
    };
    assert_eq!((from_version, to_version), (0, 1));
    assert_eq!(
        std::fs::read(backup_path).expect("backup should exist"),
        original
    );
    assert!(matches!(
        store
            .load()
            .expect("migrated settings should reload")
            .source,
        SettingsLoadSource::Existing
    ));
}

#[test]
fn export_cannot_replace_the_active_settings_file() {
    let directory = TestDirectory::new();
    let store = directory.store();
    let loaded = store.load().expect("defaults should initialize");
    assert!(
        store
            .export(&loaded.settings, &store.settings_path())
            .is_err()
    );
    assert_eq!(
        store
            .load()
            .expect("settings should survive rejected export")
            .settings,
        loaded.settings
    );
}
