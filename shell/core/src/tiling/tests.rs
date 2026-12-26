use super::*;
use crate::window::WindowId;

fn key(n: u64) -> Key {
    Key {
        id: WindowId::new(n),
        process_id: 7,
        incarnation: n,
    }
}

fn area() -> Rect {
    Rect {
        left: -1921,
        top: -300,
        right: 0,
        bottom: 780,
    }
}

#[test]
fn split_only_the_target_and_restore_the_sibling() {
    let s = Space::new(area(), 120, 8, 8).unwrap();
    let (first, left) = Layout::default().dropped(s, key(1), (-1780, 200)).unwrap();
    let (pair, right) = first.dropped(s, key(2), (-480, 250)).unwrap();
    assert_eq!(left.left, -1911);
    assert_eq!(right.right, -10);
    assert_eq!(right.left - left.right, 10);
    let (mut tree, top) = pair.dropped(s, key(3), (-480, -225)).unwrap();
    let frames = tree.frames(s).unwrap();
    assert_eq!(frames[0], (key(1), left));
    assert_eq!(frames[1], (key(3), top));
    assert_eq!(frames[2].1.top - top.bottom, 10);
    assert!(!tree.remove(Key {
        incarnation: 42,
        ..key(3)
    }));
    assert!(tree.remove(key(3)));
    assert_eq!(tree, pair);
    assert!(tree.remove(key(1)));
    assert_eq!(tree.frames(s), Some(vec![(key(2), s.area)]));
}

#[test]
fn dragging_a_shared_border_moves_the_whole_subtree_but_translation_floats() {
    let s = Space::new(area(), 96, 7, 0).unwrap();
    let (left, l) = Layout::default().snapped(s, key(1), Zone::Left).unwrap();
    let (two, _) = left.snapped(s, key(2), Zone::TopRight).unwrap();
    let (three, _) = two.snapped(s, key(3), Zone::BottomRight).unwrap();
    let changed = Rect { right: -755, ..l };
    let resized = three.resized(s, key(1), changed).unwrap();
    let items = resized.frames(s).unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[1].1.left, -748);
    assert_eq!(items[2].1.left, -748);
    assert_eq!(items[2].1.top - items[1].1.bottom, 7);
    assert!(
        three
            .resized(
                s,
                key(1),
                Rect {
                    left: l.left + 100,
                    right: l.right + 100,
                    ..l
                }
            )
            .is_none()
    );
    assert!(three.resized(s, key(1), Rect { right: -50, ..l }).is_none());
    assert!(
        three
            .resized(
                s,
                key(1),
                Rect {
                    top: l.top + 10,
                    ..changed
                }
            )
            .is_none()
    );
}

#[test]
fn snapping_a_quarter_only_splits_its_column_and_repeating_keeps_custom_ratios() {
    let s = Space::new(area(), 120, 8, 8).unwrap();
    let (one, _) = Layout::default().snapped(s, key(1), Zone::Left).unwrap();
    let (pair, right) = one.snapped(s, key(2), Zone::Right).unwrap();
    let (three, top) = pair.snapped(s, key(3), Zone::TopLeft).unwrap();
    assert!(three.frames(s).unwrap().contains(&(key(2), right)));
    let changed = Rect {
        bottom: top.bottom - 50,
        ..top
    };
    let resized = three.resized(s, key(3), changed).unwrap();
    assert_eq!(
        resized.snapped(s, key(3), Zone::TopLeft),
        Some((resized.clone(), changed))
    );
    let (four, _) = resized.snapped(s, key(4), Zone::BottomRight).unwrap();
    assert!(four.frames(s).unwrap().contains(&(key(3), changed)));
}

#[test]
fn repeated_snaps_never_duplicate_cover_or_evict_an_existing_member() {
    use Zone::{Bottom, BottomLeft, BottomRight, Left, Right, Top, TopLeft, TopRight};
    let zones = [
        Left,
        Right,
        Top,
        Bottom,
        TopLeft,
        TopRight,
        BottomLeft,
        BottomRight,
    ];
    for dpi in [96, 120, 144, 192] {
        for gap in [0, 1, 8, 32] {
            let s = Space::new(area(), dpi, gap, 0).unwrap();
            for a in zones {
                for b in zones {
                    let Some((one, _)) = Layout::default().snapped(s, key(1), a) else {
                        continue;
                    };
                    let Some((two, _)) = one.snapped(s, key(2), b) else {
                        continue;
                    };
                    for c in zones {
                        for id in [1, 3] {
                            let Some((layout, _)) = two.snapped(s, key(id), c) else {
                                continue;
                            };
                            let frames = layout.frames(s).unwrap();
                            assert_eq!(
                                frames.len(),
                                if id == 3 {
                                    3
                                } else {
                                    2
                                }
                            );
                            for (i, (k, r)) in frames.iter().enumerate() {
                                assert!(
                                    r.left >= s.area.left
                                        && r.top >= s.area.top
                                        && r.right <= s.area.right
                                        && r.bottom <= s.area.bottom
                                );
                                for (other, t) in &frames[..i] {
                                    assert_ne!(k, other);
                                    assert!(
                                        r.right + s.gap <= t.left
                                            || t.right + s.gap <= r.left
                                            || r.bottom + s.gap <= t.top
                                            || t.bottom + s.gap <= r.top
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn no_gap_portrait_uses_all_pixels_and_centre_is_neutral() {
    let s = Space::new(
        Rect {
            left: 0,
            top: 0,
            right: 1080,
            bottom: 1901,
        },
        144,
        0,
        0,
    )
    .unwrap();
    assert!(Layout::default().dropped(s, key(1), (540, 950)).is_none());
    let (one, a) = Layout::default().dropped(s, key(1), (520, 64)).unwrap();
    let (_, b) = one.dropped(s, key(2), (520, 1200)).unwrap();
    assert_eq!((a.top, a.bottom, b.top, b.bottom), (0, 950, 950, 1901));
}

#[test]
fn assist_fills_the_nearest_vacancy_without_resizing_the_first_window() {
    let work = Rect {
        left: -1440,
        top: -572,
        right: 0,
        bottom: 1988,
    };
    for dpi in [96, 120, 144, 192] {
        for gap in [0, 7, 8] {
            let s = Space::new(work, dpi, gap, gap).unwrap();
            for zone in [Zone::Top, Zone::TopLeft] {
                let (one, top) = Layout::default().snapped(s, key(1), zone).unwrap();
                let slot = one.vacancy(s, key(1)).unwrap();
                assert_eq!((slot.left, slot.right), (top.left, top.right));
                assert_eq!(slot.top - top.bottom, s.gap);
                let point = (
                    slot.left.midpoint(slot.right),
                    slot.top.midpoint(slot.bottom),
                );
                let (pair, bottom) = one.dropped(s, key(2), point).unwrap();
                assert_eq!(bottom, slot);
                assert!(pair.frames(s).unwrap().contains(&(key(1), top)));
                assert!(pair.vacancy(s, key(3)).is_none());
                if zone == Zone::Top {
                    assert!(pair.vacancy(s, key(2)).is_none());
                } else {
                    let right = pair.vacancy(s, key(2)).unwrap();
                    assert_eq!(right.left - top.right, s.gap);
                    assert_eq!((right.top, right.bottom), (top.top, bottom.bottom));
                }
            }
        }
    }
}
