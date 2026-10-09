use lotus_core::application::{ApplicationKey, WindowApplicationAssignments};
use lotus_core::dock::DockItem;
use lotus_core::settings::{DockSettings, PinnedApp};
use lotus_dock::interaction::{DockInteraction, DockInteractionIntent};
use lotus_dock::model::project_snapshot;
use lotus_dock::scene::{
    DockHitTarget, DockIcon, DockItem as SceneItem, DockMetrics, DockScene,
};

fn items() -> Vec<DockItem> {
    let settings = DockSettings {
        pinned_apps: ["alpha", "beta"]
            .into_iter()
            .map(|id| PinnedApp {
                id: id.into(),
                name: id.into(),
                launch_target: format!("C:\\apps\\{id}.exe"),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    project_snapshot(
        &settings,
        &[],
        &WindowApplicationAssignments::default(),
        &[],
        &[],
    )
}

fn scene() -> DockScene<u8> {
    DockScene::new(
        96,
        DockMetrics::defaults(),
        DockIcon::Embedded(0),
        vec![SceneItem::embedded(0, 1), SceneItem::embedded(1, 2)],
    )
    .unwrap()
}

#[test]
fn index_reassignment_cancels_a_held_click() {
    let previous = items();
    let mut current = previous.clone();
    current.swap(0, 1);
    let mut scene = scene();
    let mut interaction = DockInteraction::new((4, 4));
    interaction.pointer_pressed(&mut scene, Some(DockHitTarget::Item(0)), 30, 20);

    assert!(interaction.reconcile_sources(&mut scene, &previous, &current));
    let release = interaction.pointer_released(
        &mut scene,
        Some(DockHitTarget::Item(0)),
        30,
        20,
        &current,
    );
    assert!(release.intent.is_none());
}

#[test]
fn index_reassignment_cancels_both_pending_and_active_drags() {
    let previous = items();
    let mut current = previous.clone();
    current.swap(0, 1);

    for start_drag in [false, true] {
        let mut scene = scene();
        let mut interaction = DockInteraction::new((4, 4));
        interaction.pointer_pressed(&mut scene, Some(DockHitTarget::Item(0)), 30, 20);
        if start_drag {
            interaction.pointer_moved(&mut scene, Some(DockHitTarget::Item(0)), 35, 20);
            assert!(scene.drag().is_some());
        }
        assert!(interaction.reconcile_sources(&mut scene, &previous, &current));
        interaction.pointer_moved(&mut scene, Some(DockHitTarget::Item(1)), 80, 20);
        assert!(scene.drag().is_none());
        let release = interaction.pointer_released(
            &mut scene,
            Some(DockHitTarget::Item(1)),
            80,
            20,
            &current,
        );
        assert!(release.intent.is_none());
    }
}

#[test]
fn presentation_updates_preserve_a_held_click() {
    let previous = items();
    let mut current = previous.clone();
    current[0].display_name = "A new title".into();
    current[0].icon_source = "C:\\icons\\new.ico".into();
    let mut scene = scene();
    let mut interaction = DockInteraction::new((4, 4));
    interaction.pointer_pressed(&mut scene, Some(DockHitTarget::Item(0)), 30, 20);

    assert!(!interaction.reconcile_sources(&mut scene, &previous, &current));
    scene.set_mascot(DockIcon::Embedded(3));
    scene.replace_items(vec![SceneItem::embedded(0, 4), SceneItem::embedded(1, 5)]);
    assert_eq!(scene.interaction().hovered, Some(DockHitTarget::Item(0)));
    let release = interaction.pointer_released(
        &mut scene,
        Some(DockHitTarget::Item(0)),
        30,
        20,
        &current,
    );
    assert!(matches!(
        release.intent,
        Some(DockInteractionIntent::Activate(DockHitTarget::Item(0)))
    ));
}

#[test]
fn changing_application_or_launch_behind_a_stable_id_cancels_input() {
    let previous = items();
    let mut changes = [previous.clone(), previous.clone(), previous.clone()];
    changes[0][0].application_key = ApplicationKey::ExecutablePath("other.exe".into());
    changes[1][0].launch_target = "C:\\apps\\other.exe".into();
    changes[2][0].arguments = Some("--profile other".into());

    for current in changes {
        let mut scene = scene();
        let mut interaction = DockInteraction::new((4, 4));
        interaction.pointer_pressed(&mut scene, Some(DockHitTarget::Item(0)), 30, 20);
        assert!(interaction.reconcile_sources(&mut scene, &previous, &current));
        assert!(
            interaction
                .pointer_released(
                    &mut scene,
                    Some(DockHitTarget::Item(0)),
                    30,
                    20,
                    &current,
                )
                .intent
                .is_none()
        );
    }
}
