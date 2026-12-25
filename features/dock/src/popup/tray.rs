use super::{
    DockPopup, NonZeroPhysicalSize, PhysicalRect, PopupAction, PopupEntry, PopupIcon,
    PopupKind, TrayGesture, TrayItem, physical_rect,
};

const COLUMNS: usize = 6;
pub(super) const CAPACITY: usize = COLUMNS * 5;
const CELL: u32 = 40;
const INSET: u32 = 8;
const NAVIGATION: u32 = 32;

pub(super) struct TrayGrid {
    pub(super) size: NonZeroPhysicalSize,
    columns: u32,
    side: u32,
    edge: u32,
}

impl<Asset: Clone> DockPopup<Asset> {
    pub(super) fn tray_grid(&self, count: usize) -> TrayGrid {
        // Prefer short, complete rows. The empty state gets room for its one line.
        let rows = match count {
            0..=5 => 1,
            6..=8 | 10 => 2,
            9 | 11..=15 => 3,
            16..=24 => 4,
            _ => 5,
        };
        let columns = if count == 0 {
            4
        } else {
            count.min(CAPACITY).div_ceil(rows)
        };
        let side = self.scale.physical(if count > CAPACITY {
            INSET + NAVIGATION
        } else {
            INSET
        });
        let edge = self.scale.physical(CELL).max(1);
        let columns = u32::try_from(columns).expect("bounded tray columns");
        let rows = u32::try_from(rows).expect("bounded tray rows");
        TrayGrid {
            size: NonZeroPhysicalSize::new(
                2 * side + edge * columns,
                2 * self.scale.physical(INSET) + edge * rows,
            )
            .expect("nonzero tray size"),
            columns,
            side,
            edge,
        }
    }

    pub(super) fn tray_entries(&self, items: &[TrayItem<Asset>]) -> Vec<PopupEntry<Asset>> {
        let grid = self.tray_grid(items.len());
        let edge = grid.edge;
        let icon_size = self.scale.physical(super::ICON_DIP);
        let inset = edge.saturating_sub(icon_size) / 2;
        items
            .iter()
            .skip(self.offset)
            .take(CAPACITY)
            .enumerate()
            .map(|(index, item)| {
                let slot = u32::try_from(index).expect("bounded tray slot");
                let left = grid.side + slot % grid.columns * edge;
                let top = self.scale.physical(INSET) + slot / grid.columns * edge;
                PopupEntry {
                    action: PopupAction::Tray {
                        token: item.token,
                        icon_bounds: physical_rect(
                            left + inset,
                            top + inset,
                            icon_size,
                            icon_size,
                        ),
                        gesture: TrayGesture::Select,
                    },
                    label: item.title.clone(),
                    icon: PopupIcon::Artwork(item.icon.clone()),
                    bounds: physical_rect(left, top, edge, edge),
                    preview: None,
                    close: None,
                    active: false,
                    highlighted: self.highlighted(index + self.offset),
                    close_highlighted: false,
                }
            })
            .collect()
    }

    pub(super) fn scroll_step(&self) -> usize {
        if matches!(self.kind, PopupKind::Tray(_)) {
            COLUMNS
        } else {
            1
        }
    }

    pub(super) fn maximum_offset(&self, visible: usize, total: usize) -> usize {
        let step = self.scroll_step();
        total.saturating_sub(visible).div_ceil(step) * step
    }

    pub(super) fn tray_navigation(
        &self,
        previous: bool,
        next: bool,
    ) -> [Option<(bool, PhysicalRect)>; 2] {
        let size = self.desired_size();
        let edge = self.scale.physical(28);
        let top = size.height().saturating_sub(edge) / 2;
        let margin = self.scale.physical(6);
        [
            previous.then(|| (false, physical_rect(margin, top, edge, edge))),
            next.then(|| {
                (
                    true,
                    physical_rect(
                        size.width().saturating_sub(edge + margin),
                        top,
                        edge,
                        edge,
                    ),
                )
            }),
        ]
    }

    /// A new popup resets native tools. Within it only scrolling or keyboard
    /// selection changes the mapping, never ordinary mouse motion.
    pub fn tray_view(&self) -> Option<(usize, Option<usize>)> {
        matches!(self.kind, PopupKind::Tray(_))
            .then(|| (self.offset, self.selected.index()))
    }
}
