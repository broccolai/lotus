use lotus_core::application::{
    ApplicationKey, ApplicationPresentation, ApplicationPresentationIcon,
    ApplicationResolution, WindowApplicationAssignments, WindowApplicationFacts,
};
use lotus_core::settings::{DockSettings, PinnedApp, UpdateChannel};
use lotus_core::window::{WindowId, WindowInfo};
use lotus_dock::model::{DockModel, DockReorderRequest};

fn pinned_dock() -> (DockSettings, DockModel) {
    let settings = DockSettings {
        pinned_apps: ["first", "second"]
            .map(|id| PinnedApp {
                id: id.into(),
                name: id.into(),
                launch_target: format!(r"C:\Apps\{id}.exe"),
                ..PinnedApp::default()
            })
            .to_vec(),
        item_order: vec!["first".into(), "absent".into(), "second".into()],
        show_unpinned_running_apps: true,
        update_channel: UpdateChannel::Alpha,
        ..DockSettings::default()
    };
    let mut dock = DockModel::default();
    refresh(&mut dock, &settings, &[]);
    (settings, dock)
}

fn refresh(dock: &mut DockModel, settings: &DockSettings, windows: &[WindowInfo]) {
    let mut assignments = WindowApplicationAssignments::default();
    for window in windows {
        let key = window.key();
        assignments.by_window.insert(
            key,
            ApplicationResolution::Unregistered {
                key: ApplicationKey::Ephemeral(key),
                launch: None,
            },
        );
        assignments.presentation_by_window.insert(
            key,
            ApplicationPresentation {
                display_name: window.title.clone(),
                icon: ApplicationPresentationIcon::Source("third.exe".into()),
            },
        );
    }
    dock.rebuild(dock.project_snapshot(settings, windows, &assignments, &[], &[]));
}

fn preview(dock: &mut DockModel, applied: &DockSettings) -> Vec<String> {
    let reorder = dock
        .prepare_reorder(
            &applied.item_order,
            &DockReorderRequest {
                source_id: "first".into(),
                target_id: "second".into(),
                insert_after: true,
            },
        )
        .expect("move first after second");
    let order = reorder.order().to_vec();
    dock.preview_reorder(reorder);
    assert_eq!(dock.items()[0].id, "second");
    order
}

#[test]
fn tracker_refresh_uses_preview_until_a_failed_save_rolls_back() {
    let (applied, mut dock) = pinned_dock();
    preview(&mut dock, &applied);
    let mut windows = [WindowInfo {
        id: WindowId::new(1),
        process_id: 2,
        incarnation: 3,
        taskbar_suppressed: false,
        title: "New window".into(),
        executable_path: "third.exe".into(),
        application_facts: WindowApplicationFacts::default(),
    }];
    refresh(&mut dock, &applied, &windows);
    assert_eq!(dock.items().len(), 3);
    assert_eq!(dock.items()[0].id, "second");
    assert_eq!(applied.item_order, ["first", "absent", "second"]);

    dock.finish_reorder();
    refresh(&mut dock, &applied, &windows);
    assert_eq!(dock.items()[0].id, "first");
    assert_eq!(dock.items()[2].windows, windows);

    // DeleteTab and AddTab change membership without replacing the window.
    let key = windows[0].key();
    windows[0].taskbar_suppressed = true;
    refresh(&mut dock, &applied, &windows);
    assert_eq!(dock.items().len(), 2);
    windows[0].taskbar_suppressed = false;
    refresh(&mut dock, &applied, &windows);
    assert_eq!(dock.items()[2].windows[0].key(), key);
}

#[test]
fn committed_order_survives_refresh_and_preserves_absent_entries() {
    let (mut applied, mut dock) = pinned_dock();
    applied.item_order = preview(&mut dock, &applied);
    dock.finish_reorder();
    assert_eq!(applied.item_order, ["absent", "second", "first"]);
    refresh(&mut dock, &applied, &[]);
    assert_eq!(dock.items()[0].id, "second");
}

#[test]
fn unpin_prepares_a_candidate_without_mutating_the_shell() {
    let (applied, dock) = pinned_dock();
    let candidate = dock
        .prepare_pinned(&applied, 0, false, None)
        .expect("unpin")
        .into_settings();
    assert_eq!(candidate.pinned_apps.len(), 1);
    assert_eq!(candidate.pinned_apps[0].id, "second");
    assert_eq!(candidate.update_channel, UpdateChannel::Alpha);
    assert_eq!(applied.pinned_apps.len(), 2);
    assert!(dock.items()[0].is_pinned);
}
