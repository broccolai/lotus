//! Geometry shared by overlays and their native window hosts.

use crate::theme::metrics::{CONTROL, GAP, INSET, UNIT, WORKSPACE_FRAME_INSET};

pub const COUNTDOWN_TILE_SIDE: f32 = 56.0;
pub const DEFAULT_COUNTDOWN_WIDTH: f32 = 440.0;
pub const MIN_COUNTDOWN_WIDTH: f32 = COUNTDOWN_TILE_SIDE + 2.0 * COUNTDOWN_INSET;
pub const STACK_INSET: f32 = WORKSPACE_FRAME_INSET;
/// Logical grid spacing, also used by the host when snapping a widget.
pub const EDITOR_GRID_DIP: f64 = 8.0;
pub const EDITOR_EXIT_INSET: f32 = INSET;
pub const EDITOR_EXIT_WIDTH: f32 = 88.0;
pub const EDITOR_EXIT_SIDE: f32 = CONTROL;

pub const COUNTDOWN_INSET: f32 = 12.0;
pub const COUNTDOWN_ROW_GAP: f32 = 12.0;

/// Fits uniform tiles to a wrapping width and reports the window's logical size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CountdownLayout {
    columns: usize,
    tile_width: f32,
    column_gap: f32,
    size: [f32; 2],
}

impl CountdownLayout {
    pub fn new(count: usize, maximum_width: f32) -> Self {
        Self::fit(count, maximum_width, COUNTDOWN_TILE_SIDE, UNIT)
    }

    /// Preserve compact wrapping in narrow windows. Two named events must fit
    /// before switching to a wider layout, independent of the current event count.
    pub fn adaptive(count: usize, maximum_width: f32) -> Self {
        const NAMED: f32 = 120.0;
        if maximum_width >= 2.0 * (NAMED + COUNTDOWN_INSET) + INSET {
            Self::fit(count, maximum_width, NAMED, INSET)
        } else {
            Self::new(count, maximum_width)
        }
    }

    pub const fn named(self) -> bool {
        self.tile_width > COUNTDOWN_TILE_SIDE
    }

    pub const fn tile_width(self) -> f32 {
        self.tile_width
    }

    pub const fn column_gap(self) -> f32 {
        self.column_gap
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn fit(count: usize, maximum_width: f32, tile_width: f32, gap: f32) -> Self {
        if count == 0 {
            return Self {
                columns: 1,
                tile_width,
                column_gap: gap,
                size: [0.0; 2],
            };
        }

        let maximum_width = if maximum_width.is_finite() {
            maximum_width.max(MIN_COUNTDOWN_WIDTH)
        } else {
            DEFAULT_COUNTDOWN_WIDTH
        };
        let step = tile_width + gap;
        let available = maximum_width - 2.0 * COUNTDOWN_INSET;
        // The width yields at least one column. Saturating the conversion is fine
        // for an enormous width because the number of items is the upper bound.
        let fit = (f64::from(available) + f64::from(gap)) / f64::from(step);
        let columns = count.min(fit as usize);
        let rows = count.div_ceil(columns);
        Self {
            columns,
            tile_width,
            column_gap: gap,
            size: [
                countdown_extent(columns, tile_width, gap),
                countdown_extent(rows, COUNTDOWN_TILE_SIDE, COUNTDOWN_ROW_GAP),
            ],
        }
    }

    pub const fn columns(self) -> usize {
        self.columns
    }

    pub const fn size(self) -> [f32; 2] {
        self.size
    }
}

#[allow(clippy::cast_precision_loss)]
fn countdown_extent(count: usize, side: f32, gap: f32) -> f32 {
    // Desktop extents fit exactly in f32 at the counts a window can display.
    2.0 * COUNTDOWN_INSET + side + (count - 1) as f32 * (side + gap)
}

/// Height available to the rest of a stacked overlay after its optional first pane.
pub fn stack_remaining_height(window_height: f32, first_pane_height: Option<f32>) -> f32 {
    let reserved = first_pane_height.map_or(0.0, |height| height + GAP);
    (window_height - reserved - 2.0 * STACK_INSET).max(0.0)
}
