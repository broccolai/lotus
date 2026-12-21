use super::{
    APP_ROW_DIP, APP_WIDTH_DIP, COMPACT_ROW_DIP, COMPACT_WIDTH_DIP, DockPopup, GAP_DIP,
    MAX_COMPACT_ROWS, MAX_THUMBNAIL_CARDS, NonZeroPhysicalSize, PADDING_DIP, POWER_ROW_DIP,
    POWER_WIDTH_DIP, PhysicalRect, PhysicalUnsignedPoint, PickerWindow, PopupAction,
    PopupEntry, PopupIcon, PopupKind, PopupSymbol, THUMBNAIL_CARD_HEIGHT_DIP,
    THUMBNAIL_CARD_WIDTH_DIP, THUMBNAIL_HEADER_DIP, WindowPickerStyle, physical_rect,
    power_entries, system_entries,
};

pub(super) struct PopupHit {
    pub(super) index: usize,
    pub(super) close: bool,
    pub(super) action: PopupAction,
}

impl<Asset: Clone> DockPopup<Asset> {
    fn menu_width(&self) -> u32 {
        if matches!(&self.kind, PopupKind::App { entries, .. }
            if entries.first().is_some_and(|e| matches!(e.action, super::AppMenuAction::Recent { .. })))
        {
            COMPACT_WIDTH_DIP
        } else {
            APP_WIDTH_DIP
        }
    }

    pub fn desired_size(&self) -> NonZeroPhysicalSize {
        match &self.kind {
            PopupKind::Tray(items) => self.tray_grid(items.len()).size,
            PopupKind::System | PopupKind::FileLocation(_) | PopupKind::App { .. } => {
                self.vertical_size(self.menu_width(), APP_ROW_DIP, self.entry_count())
            }
            PopupKind::Power => {
                self.vertical_size(POWER_WIDTH_DIP, POWER_ROW_DIP, self.entry_count())
            }
            PopupKind::Picker { style, entries, .. } => {
                self.picker_size(*style, entries.len())
            }
        }
    }

    pub fn entries(&self) -> Vec<PopupEntry<Asset>> {
        match &self.kind {
            PopupKind::Tray(items) => self.tray_entries(items),
            PopupKind::System => system_entries()
                .into_iter()
                .enumerate()
                .map(|(index, (action, label, symbol))| {
                    self.menu_row(index, PopupAction::System(action), label, symbol)
                })
                .collect(),
            PopupKind::Power => power_entries()
                .into_iter()
                .enumerate()
                .map(|(index, (action, label, symbol))| {
                    self.menu_row(index, PopupAction::Power(action), label, symbol)
                })
                .collect(),
            PopupKind::FileLocation(path) => vec![self.menu_row(
                0,
                PopupAction::OpenFileLocation(path.clone()),
                "Open file location",
                PopupSymbol::Open,
            )],
            PopupKind::App {
                identity, entries, ..
            } => entries
                .iter()
                .enumerate()
                .map(|(index, entry)| {
                    let action = PopupAction::App {
                        action: entry.action.clone(),
                        identity: identity.clone(),
                    };
                    self.menu_row(index, action, &entry.label, entry.symbol)
                })
                .collect(),
            PopupKind::Picker { style, entries, .. } => {
                self.picker_entries(*style, entries)
            }
        }
    }

    fn menu_row(
        &self,
        index: usize,
        action: PopupAction,
        label: &str,
        symbol: PopupSymbol,
    ) -> PopupEntry<Asset> {
        let bounds = if matches!(self.kind, PopupKind::Power) {
            self.vertical_row(index, POWER_WIDTH_DIP, POWER_ROW_DIP)
        } else {
            self.vertical_row(index, self.menu_width(), APP_ROW_DIP)
        };
        PopupEntry {
            action,
            label: label.to_owned(),
            icon: PopupIcon::Symbol(symbol),
            bounds,
            preview: None,
            close: None,
            active: false,
            highlighted: self.highlighted(index),
            close_highlighted: false,
        }
    }

    pub(super) fn entry_count(&self) -> usize {
        match &self.kind {
            PopupKind::Tray(items) => items.len(),
            PopupKind::System => system_entries().len(),
            PopupKind::Power => power_entries().len(),
            PopupKind::FileLocation(_) => 1,
            PopupKind::App { entries, .. } => entries.len(),
            PopupKind::Picker { entries, .. } => entries.len(),
        }
    }

    fn picker_entries(
        &self,
        style: WindowPickerStyle,
        entries: &[PickerWindow<Asset>],
    ) -> Vec<PopupEntry<Asset>> {
        let visible = match style {
            WindowPickerStyle::Compact => MAX_COMPACT_ROWS,
            WindowPickerStyle::Thumbnails => MAX_THUMBNAIL_CARDS,
        };
        entries
            .iter()
            .skip(self.offset)
            .take(visible)
            .enumerate()
            .map(|(visual, entry)| {
                let index = self.offset + visual;
                let (bounds, preview, close) = match style {
                    WindowPickerStyle::Compact => {
                        let bounds =
                            self.vertical_row(visual, COMPACT_WIDTH_DIP, COMPACT_ROW_DIP);
                        let close_size = self.scale.physical(24);
                        let close = physical_rect(
                            bounds
                                .max_x()
                                .saturating_sub(close_size + self.scale.physical(8)),
                            bounds.min_y().saturating_add(
                                bounds.height().saturating_sub(close_size) / 2,
                            ),
                            close_size,
                            close_size,
                        );
                        (bounds, None, Some(close))
                    }
                    WindowPickerStyle::Thumbnails => {
                        let padding = self.scale.physical(PADDING_DIP);
                        let gap = self.scale.physical(GAP_DIP);
                        let width = self.scale.physical(THUMBNAIL_CARD_WIDTH_DIP);
                        let height = self.scale.physical(THUMBNAIL_CARD_HEIGHT_DIP);
                        let left = padding.saturating_add(
                            u32::try_from(visual)
                                .unwrap_or(u32::MAX)
                                .saturating_mul(width.saturating_add(gap)),
                        );
                        let bounds = physical_rect(left, padding, width, height);
                        let header = self.scale.physical(THUMBNAIL_HEADER_DIP);
                        let inset = self.scale.physical(4);
                        let preview = physical_rect(
                            left.saturating_add(inset),
                            padding.saturating_add(header),
                            width.saturating_sub(inset * 2),
                            height.saturating_sub(header + inset),
                        );
                        let close_size = self.scale.physical(24);
                        let close = physical_rect(
                            bounds.max_x().saturating_sub(close_size + inset),
                            bounds.min_y().saturating_add(inset),
                            close_size,
                            close_size,
                        );
                        (bounds, Some(preview), Some(close))
                    }
                };
                let close_highlighted = self.hovered == Some((index, true));
                PopupEntry {
                    action: PopupAction::Activate(entry.key),
                    label: entry.title.clone(),
                    icon: PopupIcon::Artwork(entry.icon.clone()),
                    bounds,
                    preview,
                    close,
                    active: entry.active,
                    highlighted: self.highlighted(index),
                    close_highlighted,
                }
            })
            .collect()
    }

    fn picker_size(&self, style: WindowPickerStyle, count: usize) -> NonZeroPhysicalSize {
        let visible = match style {
            WindowPickerStyle::Compact => count.clamp(1, MAX_COMPACT_ROWS),
            WindowPickerStyle::Thumbnails => count.clamp(1, MAX_THUMBNAIL_CARDS),
        };
        let visible = u32::try_from(visible).unwrap_or(u32::MAX);
        let (width, height) = match style {
            WindowPickerStyle::Compact => (
                COMPACT_WIDTH_DIP,
                PADDING_DIP * 2 + visible * COMPACT_ROW_DIP + (visible - 1) * GAP_DIP,
            ),
            WindowPickerStyle::Thumbnails => (
                PADDING_DIP * 2
                    + visible * THUMBNAIL_CARD_WIDTH_DIP
                    + (visible - 1) * GAP_DIP,
                PADDING_DIP * 2 + THUMBNAIL_CARD_HEIGHT_DIP,
            ),
        };
        NonZeroPhysicalSize::new(self.scale.physical(width), self.scale.physical(height))
            .expect("picker popup dimensions are nonzero")
    }

    fn vertical_row(
        &self,
        index: usize,
        width_dips: u32,
        height_dips: u32,
    ) -> PhysicalRect {
        let padding = self.scale.physical(PADDING_DIP);
        let gap = self.scale.physical(GAP_DIP);
        let height = self.scale.physical(height_dips);
        let top = padding.saturating_add(
            u32::try_from(index)
                .unwrap_or(u32::MAX)
                .saturating_mul(height.saturating_add(gap)),
        );
        physical_rect(
            padding,
            top,
            self.scale.physical(width_dips).saturating_sub(padding * 2),
            height,
        )
    }

    fn vertical_size(
        &self,
        width_dips: u32,
        row_dips: u32,
        count: usize,
    ) -> NonZeroPhysicalSize {
        let count = u32::try_from(count).unwrap_or(u32::MAX);
        NonZeroPhysicalSize::new(
            self.scale.physical(width_dips),
            self.scale.physical(
                PADDING_DIP * 2 + row_dips * count + GAP_DIP * count.saturating_sub(1),
            ),
        )
        .expect("popup dimensions are nonzero")
    }

    pub(super) fn highlighted(&self, index: usize) -> bool {
        self.hovered.is_some_and(|hovered| hovered.0 == index)
            || self.selected.index() == Some(index)
    }

    pub(super) fn entry_at(&self, x: i32, y: i32) -> Option<PopupHit> {
        let point =
            PhysicalUnsignedPoint::new(u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        if self.navigation_at(point).is_some() {
            return None;
        }
        self.entries()
            .into_iter()
            .enumerate()
            .find_map(|(visual, entry)| {
                let close = entry.close.is_some_and(|bounds| bounds.contains(point));
                (close || entry.bounds.contains(point)).then_some(PopupHit {
                    index: self.offset + visual,
                    close,
                    action: entry.action,
                })
            })
    }

    pub(super) fn picker_extent(&self) -> Option<(usize, usize)> {
        if let PopupKind::Tray(items) = &self.kind {
            return Some((super::tray::CAPACITY, items.len()));
        }
        let PopupKind::Picker { style, entries, .. } = &self.kind else {
            return None;
        };
        Some((
            match style {
                WindowPickerStyle::Compact => MAX_COMPACT_ROWS,
                WindowPickerStyle::Thumbnails => MAX_THUMBNAIL_CARDS,
            },
            entries.len(),
        ))
    }

    pub(super) fn keep_selection_visible(&mut self) {
        let Some((visible, total)) = self.picker_extent() else {
            return;
        };
        let Some(selected) = self.selected.index() else {
            return;
        };
        let step = self.scroll_step();
        if selected < self.offset {
            self.offset = selected / step * step;
        } else if selected >= self.offset + visible {
            self.offset = (selected + 1 - visible).div_ceil(step) * step;
        }
        self.offset = self.offset.min(self.maximum_offset(visible, total));
    }
}
