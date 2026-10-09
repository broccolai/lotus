use lotus_core::settings::{ApplicationIconOverride, DockSettings};
use lotus_settings::scene::{SettingsAction, SettingsControl, SettingsScene};

fn scene() -> SettingsScene {
    SettingsScene::new(96, DockSettings::default(), false).unwrap()
}

#[test]
fn completion_keeps_edits_made_after_submission_and_updates_revert() {
    let mut scene = scene();
    scene.set_accent_color("#112233".into());
    let submitted = scene.submission();
    let applied = scene.draft().clone();
    scene.set_foreground_color("#445566".into());

    assert!(!scene.complete_save(&submitted, applied.clone(), false));
    assert_eq!(scene.draft().accent_color, "#112233");
    assert_eq!(scene.draft().foreground_color, "#445566");
    assert!(scene.is_dirty());

    let bounds = scene.layout().bounds(SettingsControl::Revert).unwrap();
    assert_eq!(
        scene.pointer_activate(bounds.left + 1, bounds.top + 1),
        SettingsAction::Reverted,
    );
    assert_eq!(scene.draft(), &applied.normalized());
    assert!(!scene.is_dirty());
}

#[test]
fn later_edits_to_the_submitted_field_survive_completion() {
    let mut scene = scene();
    scene.set_accent_color("#112233".into());
    let submitted = scene.submission();
    let applied = scene.draft().clone();
    scene.set_accent_color("#445566".into());
    scene.complete_save(&submitted, applied, false);
    assert_eq!(scene.draft().accent_color, "#445566");
    assert!(scene.is_dirty());
}

#[test]
fn completion_without_later_edits_clears_dirty_state() {
    let mut scene = scene();
    scene.set_accent_color("#112233".into());
    let submitted = scene.submission();
    let applied = scene.draft().clone();
    scene.complete_save(&submitted, applied.clone(), false);
    assert_eq!(scene.draft(), &applied.normalized());
    assert!(!scene.is_dirty());
}

#[test]
fn completion_rebases_a_reopened_draft_on_its_own_baseline() {
    let mut scene = scene();
    scene.set_accent_color("#112233".into());
    let submitted = scene.submission();
    let applied = scene.draft().clone();
    scene.mark_applied(DockSettings::default());
    scene.set_foreground_color("#445566".into());

    scene.complete_save(&submitted, applied, false);
    assert_eq!(scene.draft().accent_color, "#112233");
    assert_eq!(scene.draft().foreground_color, "#445566");
    assert!(scene.is_dirty());
}

#[test]
fn completion_preserves_conflicting_edits_in_a_reopened_draft() {
    let mut scene = scene();
    scene.set_accent_color("#112233".into());
    let submitted = scene.submission();
    let applied = scene.draft().clone();
    scene.mark_applied(DockSettings::default());
    scene.set_accent_color("#445566".into());

    scene.complete_save(&submitted, applied, false);
    assert_eq!(scene.draft().accent_color, "#445566");
    assert!(scene.is_dirty());
}

#[test]
fn a_deferred_restart_survives_the_next_save() {
    let mut scene = scene();
    scene.set_accent_color("#112233".into());
    let submitted = scene.submission();
    let applied = scene.draft().clone();
    scene.set_foreground_color("#445566".into());

    assert!(!scene.complete_save(&submitted, applied, true));
    assert!(scene.restart_pending());
    assert!(!scene.restart_ready());

    let submitted = scene.submission();
    let applied = scene.draft().clone();
    assert!(scene.complete_save(&submitted, applied, false));
    assert!(scene.restart_ready());
    assert!(!scene.is_dirty());
}

#[test]
fn reverting_later_edits_allows_the_deferred_restart_action() {
    let mut scene = scene();
    scene.set_accent_color("#112233".into());
    let submitted = scene.submission();
    let applied = scene.draft().clone();
    scene.set_foreground_color("#445566".into());
    assert!(!scene.complete_save(&submitted, applied.clone(), true));

    let bounds = scene.layout().bounds(SettingsControl::Revert).unwrap();
    scene.pointer_activate(bounds.left + 1, bounds.top + 1);
    assert!(scene.restart_ready());
    assert!(scene.can_apply());
    let bounds = scene.layout().bounds(SettingsControl::Apply).unwrap();
    assert_eq!(
        scene.pointer_activate(bounds.left + 1, bounds.top + 1),
        SettingsAction::Apply(Box::new(applied.normalized())),
    );
}

#[test]
fn later_icon_edits_merge_with_other_saved_icons() {
    let mut scene = scene();
    let first = ApplicationIconOverride {
        id: "first".into(),
        image_path: "first.png".into(),
        ..ApplicationIconOverride::default()
    };
    let second = ApplicationIconOverride {
        id: "second".into(),
        image_path: "second.png".into(),
        ..ApplicationIconOverride::default()
    };
    scene.set_application_icon_override(first.clone());
    let submitted = scene.submission();
    let applied = scene.draft().clone();
    scene.reset_application_icon_override("first");
    scene.set_application_icon_override(second.clone());

    scene.complete_save(&submitted, applied, false);
    assert_eq!(scene.draft().application_icon_overrides, vec![second]);
    assert!(scene.is_dirty());
}

#[test]
fn saved_external_state_replaces_stale_draft_external_state() {
    let mut scene = scene();
    scene.set_accent_color("#112233".into());
    let submitted = scene.submission();
    let mut applied = scene.draft().clone();
    applied.item_order = vec!["new-order".into()];
    applied.notification_disabled_apps = vec!["new-preference".into()];
    scene.set_foreground_color("#445566".into());

    scene.complete_save(&submitted, applied, false);
    assert_eq!(scene.draft().item_order, ["new-order"]);
    assert_eq!(scene.draft().notification_disabled_apps, ["new-preference"]);
    assert_eq!(scene.draft().foreground_color, "#445566");
}
