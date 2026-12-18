//! Decide geometry without touching other processes. The caller supplies the
//! last confirmed tile only while its window still occupies that rectangle.
use super::{DOWN, LEFT, RIGHT, ScreenArea, UP, drag, near};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Placement {
    Tile(ScreenArea),
    Restore,
    Minimize,
    Maximize,
    Ignore,
}

pub(super) fn plan(
    key: u16,
    area: ScreenArea,
    last: Option<ScreenArea>,
    adjacent: impl FnOnce() -> Option<ScreenArea>,
) -> Placement {
    let mut target = area;
    let mid = area.top.midpoint(area.bottom);
    match key {
        LEFT | RIGHT => {
            let mut left = key == LEFT;
            if let Some(prior) = last {
                let same_side =
                    prior.width() < area.width() && (prior.left == area.left) == left;
                if same_side {
                    let Some(next) = adjacent() else {
                        return Placement::Restore;
                    };
                    target = next;
                    left = !left;
                } else if near(prior, half(area, !left)) {
                    return Placement::Restore;
                }
                if prior.bottom == mid {
                    target.bottom = target.top.midpoint(target.bottom);
                } else if prior.top == mid {
                    target.top = target.top.midpoint(target.bottom);
                }
            }
            Placement::Tile(half(target, left))
        }
        drag::UPPER_HALF
        | drag::LOWER_HALF
        | drag::TOP_LEFT
        | drag::TOP_RIGHT
        | drag::BOTTOM_LEFT
        | drag::BOTTOM_RIGHT => {
            if matches!(key, drag::UPPER_HALF | drag::TOP_LEFT | drag::TOP_RIGHT) {
                target.bottom = mid;
            } else {
                target.top = mid;
            }
            if matches!(key, drag::UPPER_HALF | drag::LOWER_HALF) {
                Placement::Tile(target)
            } else {
                Placement::Tile(half(
                    target,
                    matches!(key, drag::TOP_LEFT | drag::BOTTOM_LEFT),
                ))
            }
        }
        UP | DOWN => {
            let Some(mut tile) = last else {
                return if key == UP {
                    Placement::Maximize
                } else {
                    Placement::Minimize
                };
            };
            if tile.left == area.left && tile.right == area.right {
                return match (key, tile.top == mid) {
                    (UP, true) => Placement::Tile(ScreenArea {
                        bottom: mid,
                        ..area
                    }),
                    (UP, false) => Placement::Maximize,
                    (DOWN, false) => Placement::Tile(ScreenArea { top: mid, ..area }),
                    _ => Placement::Restore,
                };
            }
            match (key, tile.top == mid, tile.bottom == mid) {
                (UP, _, true) => return Placement::Maximize,
                (DOWN, true, _) => return Placement::Restore,
                (UP, true, _) => tile.top = area.top,
                (DOWN, _, true) => tile.bottom = area.bottom,
                (UP, _, _) => tile.bottom = mid,
                _ => tile.top = mid,
            }
            Placement::Tile(tile)
        }
        drag::MAXIMIZE => Placement::Maximize,
        _ => Placement::Ignore,
    }
}

fn half(mut area: ScreenArea, left: bool) -> ScreenArea {
    let mid = area.left.midpoint(area.right);
    if left {
        area.right = mid;
    } else {
        area.left = mid;
    }
    area
}

// Prefer a display sharing the most vertical space at the nearest edge.
// Never jump diagonally to a screen above or below the current row.
pub(super) fn neighbor(
    area: ScreenArea,
    key: u16,
    displays: impl Iterator<Item = ScreenArea>,
) -> Option<ScreenArea> {
    displays
        .filter_map(|other| {
            let overlap = area.bottom.min(other.bottom) - area.top.max(other.top);
            let gap = if key == LEFT {
                area.left - other.right
            } else {
                other.left - area.right
            };
            (gap >= 0 && overlap > 0).then_some(((gap, -overlap), other))
        })
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, other)| other)
}

// Map both edges in work-area coordinates. Preserve exact half/quarter seams
// across odd widths and negative desktop origins, even after repeated moves.
pub(super) fn transfer(rect: ScreenArea, from: ScreenArea, to: ScreenArea) -> ScreenArea {
    fn axis(start: i32, end: i32, a: i32, b: i32, c: i32, d: i32) -> (i32, i32) {
        let span = i64::from(b) - i64::from(a);
        let available = i64::from(d) - i64::from(c);
        if span <= 0 || available <= 0 {
            return (c, d);
        }
        let map = |value: i32| {
            if value == a.midpoint(b) {
                return c.midpoint(d);
            }
            let offset = (i64::from(value) - i64::from(a)).clamp(-span, span * 2);
            let scaled = (offset * available + span / 2).div_euclid(span);
            i32::try_from(i64::from(c) + scaled).unwrap_or(c)
        };
        let first = map(start);
        let size = map(end).saturating_sub(first).clamp(1, d - c);
        let origin = first.clamp(c, d - size);
        (origin, origin + size)
    }

    let (left, right) = axis(
        rect.left, rect.right, from.left, from.right, to.left, to.right,
    );
    let (top, bottom) = axis(
        rect.top,
        rect.bottom,
        from.top,
        from.bottom,
        to.top,
        to.bottom,
    );
    ScreenArea {
        left,
        top,
        right,
        bottom,
    }
}
