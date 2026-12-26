#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// A borderless game can span several displays. An oversized framed window
/// dragged across a display should leave the dock accessible.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FullscreenCoverage(ScreenRect);

impl FullscreenCoverage {
    pub fn classify(
        client: ScreenRect,
        nearest: ScreenRect,
        captioned: bool,
    ) -> Option<Self> {
        if captioned && !covers_monitor(nearest, client) {
            return None;
        }
        covers_monitor(client, nearest).then_some(Self(client))
    }

    pub fn covers(self, monitor: ScreenRect) -> bool {
        covers_monitor(self.0, monitor)
    }
}

fn covers_monitor(window: ScreenRect, monitor: ScreenRect) -> bool {
    // Allow two physical pixels of rounding at each edge.
    const TOLERANCE: i32 = 2;
    window.left <= monitor.left.saturating_add(TOLERANCE)
        && window.top <= monitor.top.saturating_add(TOLERANCE)
        && window.right >= monitor.right.saturating_sub(TOLERANCE)
        && window.bottom >= monitor.bottom.saturating_sub(TOLERANCE)
}

#[cfg(test)]
mod tests {
    use super::{FullscreenCoverage, ScreenRect};

    #[test]
    fn fullscreen_yields_only_covered_displays() {
        let left = ScreenRect {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let primary = ScreenRect {
            left: 0,
            right: 1920,
            ..left
        };
        let spanning = ScreenRect {
            left: left.left,
            ..primary
        };
        let work_area = ScreenRect {
            bottom: 1016,
            ..left
        };
        let rounded = ScreenRect {
            bottom: 1078,
            ..left
        };

        for (client, captioned, expected) in [
            (left, false, [true, false]),
            (work_area, false, [false, false]),
            (spanning, true, [false, false]),
            (rounded, false, [true, false]),
            (spanning, false, [true, true]),
        ] {
            let coverage = FullscreenCoverage::classify(client, left, captioned);
            let covered = [left, primary]
                .map(|display| coverage.is_some_and(|area| area.covers(display)));
            assert_eq!(covered, expected, "{client:?}, captioned={captioned}");
        }
    }
}
