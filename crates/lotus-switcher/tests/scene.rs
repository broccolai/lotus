use lotus_core::window::{TrackedWindowKey, WindowId};
use lotus_switcher::scene::{SwitcherHitTarget, SwitcherItem, SwitcherScene};
use lotus_ui::geometry::NonZeroPhysicalSize;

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

#[test]
fn high_dpi_viewports_fit_the_work_area_and_keep_every_selection_reachable() {
    let mut scene = scene(1..=20, 0);
    scene.set_dpi(192);
    scene.set_available_size(NonZeroPhysicalSize::new(1280, 600));
    for selected in 0..20 {
        scene.set_selected(selected);
        let size = scene.desired_size();
        assert!(size.width() <= 1280);
        assert!(size.height() <= 600);
        let layout = scene.layout();
        assert_eq!(layout.items.len(), 5);
        assert!(
            layout
                .items
                .iter()
                .any(|item| item.source_index == selected)
        );
        for item in layout.items {
            assert!(item.bounds.max_x() <= size.width());
            assert!(item.bounds.max_y() <= size.height());
            assert_eq!(
                scene.hit_test(
                    i32::try_from(item.close.min_x()).unwrap(),
                    i32::try_from(item.close.min_y()).unwrap()
                ),
                Some(SwitcherHitTarget::Close(item.item.key))
            );
        }
    }
}

#[test]
fn viewport_changes_invalidate_hover_and_retain_all_source_items() {
    let mut scene = scene(1..=12, 6);
    scene.pointer_move(20, 20);
    assert!(scene.hovered().is_some());
    let constrained = NonZeroPhysicalSize::new(270, 140);
    assert!(scene.set_available_size(constrained));
    assert_eq!(scene.hovered(), None);
    assert_eq!(scene.layout().items.len(), 2);
    assert!(
        scene
            .layout()
            .items
            .iter()
            .any(|item| item.source_index == 6)
    );
    assert!(!scene.set_available_size(constrained));
    assert!(scene.set_available_size(None));
    assert_eq!(scene.layout().items.len(), 7);
    assert!(
        scene
            .layout()
            .items
            .iter()
            .any(|item| item.source_index == 6)
    );
}

#[test]
fn tiny_work_areas_keep_card_and_close_hit_bounds_inside_the_surface() {
    for (width, height) in [(1, 1), (23, 19), (130, 80)] {
        let mut scene = scene(1..=10, 9);
        scene.set_dpi(288);
        scene.set_available_size(NonZeroPhysicalSize::new(width, height));
        assert!(scene.desired_size().width() <= width);
        assert!(scene.desired_size().height() <= height);
        let layout = scene.layout();
        assert_eq!(layout.items.len(), 1);
        let item = &layout.items[0];
        assert_eq!(item.source_index, 9);
        assert!(item.bounds.max_x() <= width);
        assert!(item.bounds.max_y() <= height);
        assert!(item.close.min_x() >= item.bounds.min_x());
        assert!(item.close.min_y() >= item.bounds.min_y());
        assert!(item.close.max_x() <= item.bounds.max_x());
        assert!(item.close.max_y() <= item.bounds.max_y());
    }
}

#[test]
fn fractional_dpi_surface_sizes_contain_their_rounded_card_layouts() {
    for dpi in [96, 110, 120, 144, 168, 192, 240, 288] {
        let mut scene = scene(1..=7, 3);
        scene.set_dpi(dpi);
        let size = scene.desired_size();
        for item in scene.layout().items {
            assert!(item.bounds.max_x() <= size.width());
            assert!(item.bounds.max_y() <= size.height());
        }
    }
}
