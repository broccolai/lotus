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
    refreshed.preserve_pointer_state_from(&previous);
    assert_eq!(refreshed.hovered(), Some(SwitcherHitTarget::Item(key(1))));
}

#[test]
fn reordered_targets_and_reused_handles_do_not_inherit_hover() {
    let mut previous = scene(1..=3, 1);
    previous.pointer_move(20, 20);
    let mut reordered = scene([2, 1, 3], 1);
    reordered.preserve_pointer_state_from(&previous);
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
    replaced.preserve_pointer_state_from(&previous);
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
    refreshed.preserve_pointer_state_from(&previous);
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

fn close_point(scene: &SwitcherScene<()>, index: usize) -> (i32, i32) {
    let bounds = scene.layout().items[index].close;
    (
        i32::try_from(bounds.min_x() + bounds.width() / 2).unwrap(),
        i32::try_from(bounds.min_y() + bounds.height() / 2).unwrap(),
    )
}

#[test]
fn close_release_requires_the_matching_press_and_consumes_it_once() {
    let mut scene = scene(1..=3, 0);
    let first = close_point(&scene, 0);
    let second = close_point(&scene, 1);
    assert_eq!(scene.pointer_release(first.0, first.1), None);
    scene.pointer_press(first.0, first.1);
    assert_eq!(scene.pointer_release(second.0, second.1), None);
    scene.pointer_press(20, 20);
    assert_eq!(scene.pointer_release(first.0, first.1), None);
    scene.pointer_press(first.0, first.1);
    scene.cancel_pointer_press();
    assert_eq!(scene.pointer_release(first.0, first.1), None);
    scene.pointer_press(first.0, first.1);
    assert_eq!(scene.pointer_release(first.0, first.1), Some(key(1)));
    assert_eq!(scene.pointer_release(first.0, first.1), None);
}

#[test]
fn cycling_the_viewport_cannot_close_the_replacement_under_a_held_pointer() {
    let mut scene = scene(1..=12, 0);
    let point = close_point(&scene, 0);
    scene.pointer_press(point.0, point.1);
    scene.set_selected(1);
    assert_eq!(scene.pointer_release(point.0, point.1), Some(key(1)));
    scene.pointer_press(point.0, point.1);
    scene.set_selected(8);
    assert_ne!(
        scene.hit_test(point.0, point.1),
        Some(SwitcherHitTarget::Close(key(1)))
    );
    assert_eq!(scene.pointer_release(point.0, point.1), None);
    scene.set_selected(0);
    scene.pointer_press(point.0, point.1);
    scene.set_selected(8);
    scene.set_selected(0);
    assert_eq!(scene.pointer_release(point.0, point.1), None);
}

#[test]
fn presentation_refresh_retains_a_press_but_identity_and_placement_changes_do_not() {
    let mut previous = scene(1..=3, 0);
    let point = close_point(&previous, 0);
    previous.pointer_press(point.0, point.1);
    let mut refreshed = scene(1..=3, 0);
    refreshed.preserve_pointer_state_from(&previous);
    assert_eq!(refreshed.pointer_release(point.0, point.1), Some(key(1)));
    let mut reordered = scene([2, 1, 3], 0);
    reordered.preserve_pointer_state_from(&previous);
    assert_eq!(reordered.pointer_release(point.0, point.1), None);
    let mut replaced = SwitcherScene::new(
        96,
        vec![SwitcherItem {
            key: TrackedWindowKey {
                incarnation: 2,
                ..key(1)
            },
            title: "Reused window".into(),
            icon: None::<()>,
        }],
        0,
    )
    .unwrap();
    replaced.preserve_pointer_state_from(&previous);
    let point = close_point(&replaced, 0);
    assert_eq!(replaced.pointer_release(point.0, point.1), None);
    let mut resized = scene(1..=4, 0);
    resized.preserve_pointer_state_from(&previous);
    let point = close_point(&resized, 0);
    assert_eq!(resized.pointer_release(point.0, point.1), None);
}

#[test]
fn dpi_and_work_area_changes_cancel_a_press_even_when_later_restored() {
    for change_dpi in [true, false] {
        let mut scene = scene(1..=3, 0);
        let point = close_point(&scene, 0);
        scene.pointer_press(point.0, point.1);
        if change_dpi {
            scene.set_dpi(192);
            scene.set_dpi(96);
        } else {
            scene.set_available_size(NonZeroPhysicalSize::new(250, 100));
            scene.set_available_size(None);
        }
        assert_eq!(scene.pointer_release(point.0, point.1), None);
    }
}

#[test]
fn queued_input_survives_presentation_and_selection_within_the_same_viewport() {
    let previous = scene(1..=12, 0);
    let items = (1..=12)
        .map(|id| SwitcherItem {
            key: key(id),
            title: format!("Changed title {id}"),
            icon: Some(()),
        })
        .collect();
    let mut refreshed = SwitcherScene::new(96, items, 1).unwrap();
    assert!(refreshed.preserve_pointer_state_from(&previous));
}

#[test]
fn queued_input_requires_the_complete_ordered_target_list_including_hidden_windows() {
    let previous = scene(1..=12, 0);
    for change in 0..4 {
        let mut items: Vec<_> = (1..=12)
            .map(|id| SwitcherItem {
                key: key(id),
                title: format!("Window {id}"),
                icon: None::<()>,
            })
            .collect();
        match change {
            0 => items.swap(10, 11),
            1 => items[11].key.incarnation += 1,
            2 => {
                items.pop();
            }
            _ => items[11].key.process_id += 1,
        }
        let mut changed = SwitcherScene::new(96, items, 0).unwrap();
        assert_eq!(changed.desired_size(), previous.desired_size());
        assert!(!changed.preserve_pointer_state_from(&previous));
    }
}

#[test]
fn queued_input_is_invalidated_by_viewport_dpi_or_work_area_changes() {
    let previous = scene(1..=12, 0);
    let mut shifted = scene(1..=12, 8);
    assert!(!shifted.preserve_pointer_state_from(&previous));
    let mut scaled = scene(1..=12, 0);
    scaled.set_dpi(144);
    assert!(!scaled.preserve_pointer_state_from(&previous));
    let mut constrained = scene(1..=12, 0);
    constrained.set_available_size(NonZeroPhysicalSize::new(1600, 900));
    assert!(!constrained.preserve_pointer_state_from(&previous));
}
