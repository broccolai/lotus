use lotus_core::window::{TrackedWindowKey, WindowId};
use lotus_switcher::scene::{SwitcherHitTarget, SwitcherItem, SwitcherScene};

fn key(id: u64) -> TrackedWindowKey {
    TrackedWindowKey {
        id: WindowId::new(id),
        process_id: 1,
        incarnation: 1,
    }
}

fn scene(ids: impl IntoIterator<Item = u64>, selected: usize) -> SwitcherScene<()> {
    SwitcherScene::new(
        96,
        ids.into_iter()
            .map(|id| SwitcherItem {
                key: key(id),
                title: format!("Window {id}"),
                icon: None,
            })
            .collect(),
        selected,
    )
    .unwrap()
}

#[test]
fn presentation_refresh_retains_hover_at_the_same_target_position() {
    let mut previous = scene(1..=3, 1);
    assert!(previous.pointer_move(20, 20));
    let mut refreshed = scene(1..=3, 1);
    refreshed.preserve_hover_from(&previous);
    assert_eq!(refreshed.hovered(), Some(SwitcherHitTarget::Item(key(1))));
}

#[test]
fn reordered_targets_and_reused_handles_do_not_inherit_hover() {
    let mut previous = scene(1..=3, 1);
    previous.pointer_move(20, 20);
    let mut reordered = scene([2, 1, 3], 1);
    reordered.preserve_hover_from(&previous);
    assert_eq!(reordered.hovered(), None);

    let mut replaced = SwitcherScene::<()>::new(
        96,
        vec![SwitcherItem {
            key: TrackedWindowKey {
                incarnation: 2,
                ..key(1)
            },
            title: "Replacement".into(),
            icon: None,
        }],
        0,
    )
    .unwrap();
    replaced.preserve_hover_from(&previous);
    assert_eq!(replaced.hovered(), None);
}

#[test]
fn cycling_retains_hover_until_the_viewport_moves() {
    let mut scene = scene(1..=12, 0);
    scene.pointer_move(20, 20);
    assert!(scene.set_selected(1));
    assert_eq!(scene.hovered(), Some(SwitcherHitTarget::Item(key(1))));
    assert!(scene.set_selected(8));
    assert_eq!(scene.hovered(), None);
}

#[test]
fn dpi_changes_clear_hover_in_both_mutation_and_refresh() {
    let mut previous = scene(1..=3, 1);
    previous.pointer_move(20, 20);
    let mut refreshed = scene(1..=3, 1);
    assert!(refreshed.set_dpi(144));
    refreshed.preserve_hover_from(&previous);
    assert_eq!(refreshed.hovered(), None);
    assert!(previous.set_dpi(144));
    assert_eq!(previous.hovered(), None);
}
