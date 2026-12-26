use super::*;

fn items(order: &str) -> Vec<DockItem<char>> {
    order
        .chars()
        .enumerate()
        .map(|(index, icon)| {
            let mut item = DockItem::embedded(index, icon);
            item.set_identity(icon.to_string());
            item
        })
        .collect()
}

fn frame(scene: &DockScene<char>, presenter: &mut DockPresenter, now: Instant) -> bool {
    let size = scene.desired_size();
    presenter
        .present_at(scene, size.width(), size.height(), now)
        .1
}

#[test]
fn skipped_paint_never_exposes_unpresented_buttons() {
    let mut scene = DockScene::new(
        96,
        DockMetrics::defaults(),
        DockIcon::Embedded('*'),
        items("abc"),
    )
    .unwrap();
    let mut presenter = DockPresenter::default();
    let now = Instant::now();
    frame(&scene, &mut presenter, now);
    let old = scene.painted_icon_left(1).unwrap();
    let size = scene.desired_size();
    let _ = presenter.prepare_at(&scene, size.width(), size.height(), now);
    assert_eq!(scene.painted_icon_left(1), Some(old));
    scene.replace_items(items("de"));
    assert_eq!(scene.hit_test(old, 24), None);
    let size = scene.desired_size();
    let _ = presenter.prepare_at(&scene, size.width(), size.height(), now);
    assert_eq!(scene.painted_icon_left(0), None);
    scene.painted_buttons(|_, _| panic!("unpresented drag target"));
    let (_, _, hits) =
        presenter.prepare_at(&scene, size.width(), size.height(), now + EXIT_DURATION);
    scene.commit_frame(hits);
    assert!(scene.painted_icon_left(0).is_some());
}

#[test]
fn interrupted_close_keeps_the_visible_identity_and_popup_center() {
    for anchor in [DockAnchor::Left, DockAnchor::Center, DockAnchor::Right] {
        let mut scene = DockScene::new(
            96,
            DockMetrics::defaults(),
            DockIcon::Embedded('*'),
            items("abc"),
        )
        .unwrap();
        scene.set_anchor(anchor);
        let mut presenter = DockPresenter::default();
        let start = Instant::now();
        assert!(!frame(&scene, &mut presenter, start));
        let source = usize::from(anchor == DockAnchor::Right);
        let old = scene.painted_icon_left(1).unwrap();
        let order = if source == 0 {
            "bc"
        } else {
            "ab"
        };
        scene.transition_items(items(order), start);
        assert!(frame(&scene, &mut presenter, start));
        assert_eq!(scene.painted_icon_left(source), Some(old));

        let turn = start + EXIT_DURATION / 3;
        assert!(frame(&scene, &mut presenter, turn));
        let moving = scene.painted_icon_left(source).unwrap();
        assert_ne!(moving, old);
        let center = moving + scene.icon_size_pixels() / 2;
        assert_eq!(
            scene.popup_target(center, 24),
            Some((DockHitTarget::Item(source), center))
        );

        scene.transition_items(items("abc"), turn);
        assert!(!scene.has_departures());
        assert!(frame(&scene, &mut presenter, turn));
        assert_eq!(scene.painted_icon_left(1), Some(moving));
        assert!(!frame(&scene, &mut presenter, turn + EXIT_DURATION));
        assert_eq!(scene.painted_icon_left(1), Some(old));
    }
}

#[test]
fn regrab_uses_the_painted_position_but_drops_against_fixed_slots() {
    let mut scene = DockScene::new(
        144,
        DockMetrics::defaults(),
        DockIcon::Embedded('*'),
        items("abc"),
    )
    .unwrap();
    let mut presenter = DockPresenter::default();
    let start = Instant::now();
    frame(&scene, &mut presenter, start);
    let old = scene.painted_icon_left(1).unwrap();
    scene.set_pressed(Some(DockHitTarget::Item(0)));
    scene.begin_drag(0, 0);
    scene.update_drag(160);
    frame(&scene, &mut presenter, start);
    assert!(!scene.replace_status_items(Vec::new()));
    scene.set_pressed(None);
    let release = start + EXIT_DURATION / 4;
    scene.cancel_drag();
    scene.replace_items(items("bca"));
    assert!(frame(&scene, &mut presenter, release));
    let moving = scene.painted_icon_left(0).unwrap();
    assert!(moving < old);
    scene.begin_drag(0, 0);
    frame(&scene, &mut presenter, release);
    assert_eq!(scene.painted_icon_left(0), Some(moving));
    scene.update_drag(160);
    let size = scene.desired_size();
    let layout = scene.layout(size.width(), size.height());
    assert_eq!(
        scene
            .drag()
            .unwrap()
            .placement(&layout.items)
            .unwrap()
            .destination,
        2
    );
    scene.set_reduced_motion(true);
    assert!(!frame(&scene, &mut presenter, release));
    assert_eq!(
        scene.painted_icon_left(0),
        Some(layout.items[2].bounds.left)
    );
    scene.cancel_drag();
    scene.transition_items(items("bc"), release);
    assert!(!scene.has_departures());
    assert!(!frame(&scene, &mut presenter, release));
}

#[test]
fn settling_an_odd_width_slot_does_not_restart_motion_after_resize() {
    let mut scene = DockScene::new(
        144,
        DockMetrics::defaults(),
        DockIcon::Embedded('*'),
        items("abc"),
    )
    .unwrap();
    let mut presenter = DockPresenter::default();
    let start = Instant::now();
    frame(&scene, &mut presenter, start);
    scene.transition_items(items("ac"), start);
    frame(&scene, &mut presenter, start);
    let end = start + EXIT_DURATION;
    assert!(scene.advance_departure(end));
    assert!(!frame(&scene, &mut presenter, end));
    let size = scene.desired_size();
    for item in scene.layout(size.width(), size.height()).items {
        assert_eq!(
            scene.painted_icon_left(item.source_index),
            Some(item.bounds.left)
        );
    }
}
