use std::time::{Duration, Instant};

use lotus_dock::scene::{
    DockHitTarget, DockIcon, DockItem, DockItemIdentity, DockMetrics, DockPresenter,
    DockScene, EXIT_DURATION,
};
use lotus_ui::presentation::{PresentationPrimitive, PresentationRect};

fn item(index: usize, identity: &str, icon: u8) -> DockItem<u8> {
    let mut item = DockItem::embedded(index, icon);
    item.set_identity(identity);
    item
}

fn scene(items: Vec<DockItem<u8>>) -> DockScene<u8> {
    let mut scene =
        DockScene::new(96, DockMetrics::defaults(), DockIcon::Embedded(0), items).unwrap();
    scene.set_launcher_button_visible(false);
    scene
}

fn icon(
    presenter: &mut DockPresenter,
    scene: &DockScene<u8>,
    now: Instant,
    asset: u8,
) -> (PresentationRect, f32) {
    let size = scene.desired_size();
    presenter
        .present_at(scene, size.width(), size.height(), now)
        .0
        .primitives
        .into_iter()
        .find_map(|primitive| match primitive {
            PresentationPrimitive::Icon {
                icon: DockIcon::Embedded(value),
                bounds,
                opacity,
                ..
            } if value == asset => Some((bounds, opacity)),
            _ => None,
        })
        .unwrap()
}

#[test]
fn motion_follows_identity_when_source_indices_are_reassigned() {
    let now = Instant::now();
    let mut scene = scene(vec![item(0, "alpha", 1), item(1, "beta", 2)]);
    let mut presenter = DockPresenter::default();
    scene.set_pressed(Some(DockHitTarget::Item(1)));
    icon(&mut presenter, &scene, now, 2);
    let pressed = icon(&mut presenter, &scene, now + Duration::from_millis(100), 2).0;

    scene.replace_items(vec![item(0, "beta", 2), item(1, "gamma", 3)]);
    scene.set_pressed(Some(DockHitTarget::Item(0)));
    let moved = icon(&mut presenter, &scene, now + Duration::from_millis(100), 2).0;
    let fresh = icon(&mut presenter, &scene, now + Duration::from_millis(100), 3).0;
    assert!((pressed.width() - moved.width()).abs() < 0.001);
    assert!((fresh.width() - 38.0).abs() < f32::EPSILON);
    assert!(moved.width() < fresh.width());
}

#[test]
fn staggered_departures_have_independent_opacity_and_retirement() {
    let now = Instant::now();
    let mut scene = scene(vec![
        item(0, "alpha", 1),
        item(1, "beta", 2),
        item(2, "gamma", 3),
    ]);
    let mut presenter = DockPresenter::default();
    scene.transition_items(vec![item(0, "beta", 2), item(1, "gamma", 3)], now);
    let halfway = now + EXIT_DURATION / 2;
    scene.transition_items(vec![item(0, "gamma", 3)], halfway);
    assert!((icon(&mut presenter, &scene, halfway, 1).1 - 0.5).abs() < f32::EPSILON);
    assert!((icon(&mut presenter, &scene, halfway, 2).1 - 1.0).abs() < f32::EPSILON);

    assert!(scene.advance_departure(now + EXIT_DURATION));
    assert_eq!(scene.items().len(), 2);
    assert_eq!(
        scene.items()[0].identity(),
        &DockItemIdentity::Named("beta".into())
    );
    assert!(
        (icon(&mut presenter, &scene, now + EXIT_DURATION, 2).1 - 0.5).abs() < f32::EPSILON
    );
    assert!(scene.advance_departure(halfway + EXIT_DURATION));
    assert!(!scene.has_departures());
    assert_eq!(scene.items(), &[item(0, "gamma", 3)]);
    assert!(!scene.advance_departure(halfway + EXIT_DURATION));
}

#[test]
fn visual_refresh_preserves_departure_clock_and_latest_survivor_icon() {
    let now = Instant::now();
    let mut scene = scene(vec![item(0, "alpha", 1), item(1, "beta", 2)]);
    scene.transition_items(vec![item(0, "beta", 2)], now);
    scene.transition_items(vec![item(0, "beta", 4)], now + EXIT_DURATION / 2);
    let mut presenter = DockPresenter::default();
    assert!(
        (icon(&mut presenter, &scene, now + EXIT_DURATION / 2, 1).1 - 0.5).abs()
            < f32::EPSILON
    );
    assert!(scene.advance_departure(now + EXIT_DURATION));
    assert_eq!(scene.items(), &[item(0, "beta", 4)]);
}

#[test]
fn reappearing_identity_cancels_its_old_departure() {
    let now = Instant::now();
    let mut scene = scene(vec![item(0, "alpha", 1)]);
    scene.transition_items(Vec::new(), now);
    scene.transition_items(vec![item(0, "alpha", 2)], now + EXIT_DURATION / 2);
    assert!(!scene.has_departures());
    assert_eq!(scene.items(), &[item(0, "alpha", 2)]);
    assert!(!scene.advance_departure(now + EXIT_DURATION));
}

#[test]
fn a_new_monitor_presenter_uses_the_existing_departure_clock() {
    let now = Instant::now();
    let mut primary = scene(vec![item(0, "alpha", 1), item(1, "beta", 2)]);
    primary.transition_items(vec![item(0, "beta", 2)], now);
    let halfway = now + EXIT_DURATION / 2;
    let mut replica = primary.clone();
    replica.set_dpi(192);
    replica.transition_items(vec![item(0, "beta", 4)], halfway);
    let mut primary_presenter = DockPresenter::default();
    let mut replica_presenter = DockPresenter::default();
    let (primary_bounds, primary_opacity) =
        icon(&mut primary_presenter, &primary, halfway, 1);
    let (replica_bounds, replica_opacity) =
        icon(&mut replica_presenter, &replica, halfway, 1);
    assert!((primary_opacity - 0.5).abs() < f32::EPSILON);
    assert!((replica_opacity - primary_opacity).abs() < f32::EPSILON);
    assert!((replica_bounds.width() - primary_bounds.width() * 2.0).abs() < 0.001);
    assert!(primary.advance_departure(now + EXIT_DURATION));
    assert!(replica.advance_departure(now + EXIT_DURATION));
    assert_eq!(replica.items(), &[item(0, "beta", 4)]);
}

#[test]
fn the_last_departure_restores_the_latest_requested_order() {
    let now = Instant::now();
    let mut scene = scene(vec![
        item(0, "alpha", 1),
        item(1, "beta", 2),
        item(2, "gamma", 3),
    ]);
    let current = vec![item(0, "gamma", 3), item(1, "beta", 2)];
    scene.transition_items(current.clone(), now);
    assert!(scene.has_departures());
    assert!(scene.advance_departure(now + EXIT_DURATION));
    assert_eq!(scene.items(), current);
}

#[test]
fn departing_visuals_have_no_click_or_drag_target() {
    let now = Instant::now();
    let mut scene = scene(vec![item(0, "alpha", 1), item(1, "beta", 2)]);
    scene.transition_items(Vec::new(), now);
    let size = scene.desired_size();
    let layout = scene.layout(size.width(), size.height());
    for item in layout.items {
        assert_eq!(
            scene
                .layout(size.width(), size.height())
                .hit_test(item.hit_bounds.left + 1, item.hit_bounds.top + 1),
            None,
        );
        assert!(!scene.begin_drag(item.source_index, 30, 20));
    }
}
