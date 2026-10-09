use std::num::NonZeroU32;

use lotus_ui::geometry::{DpiScale, NonZeroPhysicalSize};

use super::{LauncherResultKind, LauncherScene};

const DIPS_PER_INCH: u64 = 96;
const PANEL_WIDTH_DIP: u32 = 560;
const QUERY_LEFT_DIP: u32 = 12;
const QUERY_TOP_DIP: u32 = 12;
const QUERY_HEIGHT_DIP: u32 = 50;
const RESULTS_TOP_DIP: u32 = 68;
const ROW_SLOT_HEIGHT_DIP: u32 = 58;
const ROW_MARGIN_X_DIP: u32 = 12;
const ROW_MARGIN_Y_DIP: u32 = 2;
const ROW_BORDER_DIP: u32 = 1;
const ROW_PADDING_X_DIP: u32 = 12;
const ROW_PADDING_Y_DIP: u32 = 5;
const PANEL_BOTTOM_PADDING_DIP: u32 = 12;
const FOOTER_HEIGHT_DIP: u32 = 38;
const FOOTER_HORIZONTAL_INSET_DIP: u32 = 20;
const FOOTER_SEPARATOR_INSET_DIP: u32 = 12;
const ICON_COLUMN_DIP: u32 = 38;
const ICON_CELL_DIP: u32 = 28;
const RESULT_ICON_DIP: u32 = 26;
const COMMAND_BADGE_WIDTH_DIP: u32 = 52;
const COMMAND_BADGE_HEIGHT_DIP: u32 = 24;
const COMMAND_BADGE_GAP_DIP: u32 = 8;

impl<Asset> LauncherScene<Asset> {
    /// The number of complete result rows that fit, retaining one row when the
    /// work area is too small for the normal query and footer chrome.
    pub fn result_capacity(dpi: u32, available: NonZeroPhysicalSize) -> usize {
        let scale = DpiScale::from_system(dpi);
        let chrome = scale
            .physical(RESULTS_TOP_DIP)
            .saturating_sub(scale.physical(ROW_MARGIN_Y_DIP))
            .saturating_add(scale.physical(PANEL_BOTTOM_PADDING_DIP))
            .saturating_add(scale.physical(FOOTER_HEIGHT_DIP));
        usize::try_from(
            available.height().saturating_sub(chrome)
                / scale.physical(ROW_SLOT_HEIGHT_DIP).max(1),
        )
        .unwrap_or(usize::MAX)
        .max(1)
    }

    pub fn result_icon_size(&self) -> NonZeroU32 {
        nonzero(self.scale(RESULT_ICON_DIP))
    }

    pub fn desired_size(&self) -> LauncherSize {
        let displayed_slots = self.results.len().max(1);
        let displayed_slots = u32::try_from(displayed_slots).unwrap_or(u32::MAX);
        let content_height = self
            .scale(RESULTS_TOP_DIP)
            .saturating_add(displayed_slots.saturating_mul(self.scale(ROW_SLOT_HEIGHT_DIP)))
            .saturating_sub(self.scale(ROW_MARGIN_Y_DIP))
            .saturating_add(self.scale(PANEL_BOTTOM_PADDING_DIP))
            .saturating_add(self.scale(FOOTER_HEIGHT_DIP));

        LauncherSize {
            width: nonzero(
                self.scale(PANEL_WIDTH_DIP).min(
                    self.available_size
                        .map_or(u32::MAX, NonZeroPhysicalSize::width),
                ),
            ),
            height: nonzero(
                content_height.min(
                    self.available_size
                        .map_or(u32::MAX, NonZeroPhysicalSize::height),
                ),
            ),
        }
    }

    pub fn layout(&self) -> LauncherLayout {
        let size = self.desired_size();
        let query = PixelRect {
            left: self.scale(QUERY_LEFT_DIP),
            top: self.scale(QUERY_TOP_DIP),
            width: size
                .width()
                .saturating_sub(self.scale(QUERY_LEFT_DIP).saturating_mul(2)),
            height: self.scale(QUERY_HEIGHT_DIP),
        };
        let results_top = self.scale(RESULTS_TOP_DIP);
        let rows = self.result_rows(size, results_top);
        let footer = self.footer_layout(size);

        let mut layout = LauncherLayout {
            size,
            query,
            rows: rows.bounds,
            row_surfaces: rows.surfaces,
            row_contents: rows.contents,
            row_icon_cells: rows.icon_cells,
            row_icons: rows.icons,
            row_texts: rows.texts,
            action_badges: rows.badges,
            empty_state: self.empty_state(size, results_top, footer.separator.top),
            footer_separator: footer.separator,
            footer_label: footer.label,
            footer_time: footer.time,
            scrollbar_thumb: self.scrollbar_thumb(size, results_top, footer.separator.top),
            selected: self.selected,
            hovered: self.hovered,
        };
        layout.clip_to_size();
        layout
    }

    fn result_rows(&self, size: LauncherSize, results_top: u32) -> LauncherRows {
        let row_slot_height = self.scale(ROW_SLOT_HEIGHT_DIP);
        let bounds = self
            .results
            .iter()
            .enumerate()
            .map(|(index, _)| PixelRect {
                left: 0,
                top: results_top.saturating_add(
                    u32::try_from(index)
                        .unwrap_or(u32::MAX)
                        .saturating_mul(row_slot_height),
                ),
                width: size.width(),
                height: row_slot_height,
            })
            .collect::<Vec<_>>();
        let margin_x = self.scale(ROW_MARGIN_X_DIP);
        let margin_y = self.scale(ROW_MARGIN_Y_DIP);
        let surfaces = bounds
            .iter()
            .map(|row| PixelRect {
                left: margin_x,
                top: row.top.saturating_add(margin_y),
                width: row.width.saturating_sub(margin_x.saturating_mul(2)),
                height: row.height.saturating_sub(margin_y.saturating_mul(2)),
            })
            .collect::<Vec<_>>();
        let content_inset_x = self.scale(ROW_BORDER_DIP.saturating_add(ROW_PADDING_X_DIP));
        let content_inset_y = self.scale(ROW_BORDER_DIP.saturating_add(ROW_PADDING_Y_DIP));
        let contents = surfaces
            .iter()
            .map(|surface| PixelRect {
                left: surface.left.saturating_add(content_inset_x),
                top: surface.top.saturating_add(content_inset_y),
                width: surface
                    .width
                    .saturating_sub(content_inset_x.saturating_mul(2)),
                height: surface
                    .height
                    .saturating_sub(content_inset_y.saturating_mul(2)),
            })
            .collect::<Vec<_>>();
        let icon_cell_size = self.scale(ICON_CELL_DIP);
        let icon_size = self.scale(RESULT_ICON_DIP);
        let icon_cells = contents
            .iter()
            .map(|content| PixelRect {
                left: content.left,
                top: content.top,
                width: icon_cell_size,
                height: content.height,
            })
            .collect::<Vec<_>>();
        let icons = self
            .results
            .iter()
            .zip(&icon_cells)
            .map(|(result, cell)| {
                result.icon.as_ref().map(|_| PixelRect {
                    left: cell
                        .left
                        .saturating_add((cell.width.saturating_sub(icon_size)) / 2),
                    top: cell
                        .top
                        .saturating_add((cell.height.saturating_sub(icon_size)) / 2),
                    width: icon_size,
                    height: icon_size,
                })
            })
            .collect::<Vec<_>>();
        let icon_column = self.scale(ICON_COLUMN_DIP);
        let badge_width = self.scale(COMMAND_BADGE_WIDTH_DIP);
        let badge_height = self.scale(COMMAND_BADGE_HEIGHT_DIP);
        let badge_gap = self.scale(COMMAND_BADGE_GAP_DIP);
        let badges = self
            .results
            .iter()
            .zip(&contents)
            .map(|(result, content)| {
                (result.kind != LauncherResultKind::Application).then_some(PixelRect {
                    left: content
                        .left
                        .saturating_add(content.width.saturating_sub(badge_width)),
                    top: content
                        .top
                        .saturating_add(content.height.saturating_sub(badge_height) / 2),
                    width: badge_width,
                    height: badge_height,
                })
            })
            .collect::<Vec<_>>();
        let texts = contents
            .iter()
            .zip(&badges)
            .map(|(content, badge)| PixelRect {
                left: content.left.saturating_add(icon_column),
                top: content.top,
                width: content.width.saturating_sub(icon_column).saturating_sub(
                    badge.map_or(0, |_| badge_width.saturating_add(badge_gap)),
                ),
                height: content.height,
            })
            .collect::<Vec<_>>();

        LauncherRows {
            bounds,
            surfaces,
            contents,
            icon_cells,
            icons,
            texts,
            badges,
        }
    }

    fn scrollbar_thumb(
        &self,
        size: LauncherSize,
        results_top: u32,
        footer_top: u32,
    ) -> Option<PixelRect> {
        let visible = self.results.len();
        if visible == 0 || self.total_results <= visible {
            return None;
        }

        let inset = self.scale(6);
        let width = self.scale(3).max(1);
        let track_top = results_top.saturating_add(inset);
        let track_height = footer_top.saturating_sub(inset).saturating_sub(track_top);
        let proportional = u32::try_from(
            u64::from(track_height) * u64::try_from(visible).unwrap_or(u64::MAX)
                / u64::try_from(self.total_results).unwrap_or(u64::MAX),
        )
        .unwrap_or(track_height);
        let thumb_height = proportional.max(self.scale(20)).min(track_height);
        let travel = track_height.saturating_sub(thumb_height);
        let maximum_start = self.total_results.saturating_sub(visible);
        let offset = u32::try_from(
            u64::from(travel)
                * u64::try_from(self.first_visible_result).unwrap_or(u64::MAX)
                / u64::try_from(maximum_start).unwrap_or(1),
        )
        .unwrap_or(travel);

        Some(PixelRect {
            left: size.width().saturating_sub(inset).saturating_sub(width),
            top: track_top.saturating_add(offset),
            width,
            height: thumb_height,
        })
    }

    fn footer_layout(&self, size: LauncherSize) -> LauncherFooterLayout {
        let height = self.scale(FOOTER_HEIGHT_DIP);
        let top = size.height().saturating_sub(height);
        let separator_inset = self.scale(FOOTER_SEPARATOR_INSET_DIP);
        let horizontal_inset = self.scale(FOOTER_HORIZONTAL_INSET_DIP);
        let text_width = size
            .width()
            .saturating_sub(horizontal_inset.saturating_mul(2))
            / 2;

        LauncherFooterLayout {
            separator: PixelRect {
                left: separator_inset,
                top,
                width: size
                    .width()
                    .saturating_sub(separator_inset.saturating_mul(2)),
                height: self.scale(1),
            },
            label: PixelRect {
                left: horizontal_inset,
                top,
                width: text_width,
                height,
            },
            time: PixelRect {
                left: size
                    .width()
                    .saturating_sub(horizontal_inset.saturating_add(text_width)),
                top,
                width: text_width,
                height,
            },
        }
    }

    fn empty_state(
        &self,
        size: LauncherSize,
        results_top: u32,
        footer_top: u32,
    ) -> Option<PixelRect> {
        self.results.is_empty().then_some(PixelRect {
            left: 0,
            top: results_top,
            width: size.width(),
            height: footer_top.saturating_sub(results_top),
        })
    }

    fn scale(&self, dips: u32) -> u32 {
        let scaled = u64::from(dips) * u64::from(self.dpi.get());
        u32::try_from((scaled + DIPS_PER_INCH / 2) / DIPS_PER_INCH).unwrap_or(u32::MAX)
    }
}

struct LauncherFooterLayout {
    separator: PixelRect,
    label: PixelRect,
    time: PixelRect,
}

struct LauncherRows {
    bounds: Vec<PixelRect>,
    surfaces: Vec<PixelRect>,
    contents: Vec<PixelRect>,
    icon_cells: Vec<PixelRect>,
    icons: Vec<Option<PixelRect>>,
    texts: Vec<PixelRect>,
    badges: Vec<Option<PixelRect>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LauncherSize {
    width: NonZeroU32,
    height: NonZeroU32,
}

impl LauncherSize {
    pub const fn width(self) -> u32 {
        self.width.get()
    }

    pub const fn height(self) -> u32 {
        self.height.get()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PixelRect {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    fn clip_to(self, width: u32, height: u32) -> Self {
        let left = self.left.min(width);
        let top = self.top.min(height);
        Self {
            left,
            top,
            width: self.width.min(width.saturating_sub(left)),
            height: self.height.min(height.saturating_sub(top)),
        }
    }

    fn contains(self, x: u32, y: u32) -> bool {
        x >= self.left
            && x < self.left.saturating_add(self.width)
            && y >= self.top
            && y < self.top.saturating_add(self.height)
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct LauncherLayout {
    pub size: LauncherSize,
    pub query: PixelRect,
    pub rows: Vec<PixelRect>,
    pub row_surfaces: Vec<PixelRect>,
    pub row_contents: Vec<PixelRect>,
    pub row_icon_cells: Vec<PixelRect>,
    pub row_icons: Vec<Option<PixelRect>>,
    pub row_texts: Vec<PixelRect>,
    pub action_badges: Vec<Option<PixelRect>>,
    pub empty_state: Option<PixelRect>,
    pub footer_separator: PixelRect,
    pub footer_label: PixelRect,
    pub footer_time: PixelRect,
    pub scrollbar_thumb: Option<PixelRect>,
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
}

impl LauncherLayout {
    fn clip_to_size(&mut self) {
        let width = self.size.width();
        let height = self.size.height();
        self.query = self.query.clip_to(width, height);
        let results_bottom = self.footer_separator.top.min(height);
        for rectangles in [
            &mut self.rows,
            &mut self.row_surfaces,
            &mut self.row_contents,
            &mut self.row_icon_cells,
            &mut self.row_texts,
        ] {
            for rectangle in rectangles {
                *rectangle = rectangle.clip_to(width, results_bottom);
            }
        }
        for rectangles in [&mut self.row_icons, &mut self.action_badges] {
            for rectangle in rectangles.iter_mut().flatten() {
                *rectangle = rectangle.clip_to(width, results_bottom);
            }
        }
        for rectangle in [&mut self.empty_state, &mut self.scrollbar_thumb]
            .into_iter()
            .flatten()
        {
            *rectangle = rectangle.clip_to(width, results_bottom);
        }
        for rectangle in [
            &mut self.footer_separator,
            &mut self.footer_label,
            &mut self.footer_time,
        ] {
            *rectangle = rectangle.clip_to(width, height);
        }
    }

    pub fn hit_test_result(&self, x: u32, y: u32) -> Option<usize> {
        self.rows.iter().position(|row| row.contains(x, y))
    }
}

fn nonzero(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).unwrap_or(NonZeroU32::MIN)
}
