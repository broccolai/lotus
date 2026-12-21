use lotus_core::application::{
    ApplicationEntry, ApplicationKey, ApplicationResolution, PinnedApplicationAssignment,
    WindowApplicationAssignments, WindowApplicationFacts,
};
use lotus_core::dock::{DockProjection, project_dock};
use lotus_core::settings::PinnedApp;
use lotus_core::window::{WindowId, WindowInfo};

#[test]
fn exact_launcher_wins_and_only_unclaimed_windows_form_running_items() {
    let pins = ["default", "work"].map(|id| PinnedApp {
        id: id.into(),
        name: id.into(),
        launch_target: "browser.exe".into(),
        ..PinnedApp::default()
    });
    let group = ApplicationKey::Registered("browser".into());
    let pinned = pins.each_ref().map(|pin| PinnedApplicationAssignment {
        key: group.clone(),
        registered_index: None,
        launcher: Some(ApplicationEntry::new(&pin.name, &pin.launch_target, None)),
    });
    let windows = [1, 2, 3, 4, 5].map(|id| WindowInfo {
        id: WindowId::new(id),
        process_id: 1,
        incarnation: 1,
        taskbar_suppressed: false,
        title: id.to_string(),
        executable_path: if id == 5 {
            "hidden.exe"
        } else {
            "browser.exe"
        }
        .into(),
        application_facts: WindowApplicationFacts::default(),
    });
    let mut assignments = WindowApplicationAssignments::default();
    for window in &windows[..3] {
        assignments.by_window.insert(
            window.key(),
            ApplicationResolution::Associated { key: group.clone() },
        );
    }
    assignments
        .launcher_by_window
        .insert(windows[1].key(), pinned[1].launcher.clone().unwrap());
    let projection = DockProjection {
        pinned_apps: &pins,
        hidden_executables: &["absent.exe".into(), "HIDDEN.EXE".into()],
        item_order: &[],
        show_unpinned_running_apps: true,
        assignments: &assignments,
        applications: &[],
        pinned_applications: &pinned,
    };
    let items = project_dock(&windows, projection);
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].windows, [windows[0].clone(), windows[2].clone()]);
    assert_eq!(items[1].windows, windows[1..2]);
    assert_eq!(items[2].windows, windows[3..4]);
    let pins_only = project_dock(
        &windows,
        DockProjection {
            show_unpinned_running_apps: false,
            ..projection
        },
    );
    assert_eq!(pins_only, items[..2]);
}
