use super::{
    APP_ROW_DIP, APP_WIDTH_DIP, COMPACT_ROW_DIP, COMPACT_WIDTH_DIP, DockPopup, GAP_DIP,
    MAX_COMPACT_ROWS, MAX_THUMBNAIL_CARDS, MENU_WIDTH_DIP, NonZeroPhysicalSize,
    PADDING_DIP, POWER_ROW_DIP, POWER_WIDTH_DIP, PhysicalRect, PhysicalUnsignedPoint,
    PickerWindow, PopupAction, PopupEntry, PopupIcon, PopupKind, PopupSymbol,
    THUMBNAIL_CARD_HEIGHT_DIP, THUMBNAIL_CARD_WIDTH_DIP, THUMBNAIL_HEADER_DIP,
    WindowPickerStyle, physical_rect, power_entries, system_entries,
};

struct PickerPage {
    size: NonZeroPhysicalSize,
    visible: usize,
    side: u32,
    width: u32,
    height: u32,
    stride: u32,
}

pub(super) struct PopupHit {
    pub(super) index: usize,
    pub(super) close: bool,
    pub(super) action: PopupAction,
}

impl<Asset: Clone> DockPopup<Asset> {
    fn menu_width(&self) -> u32 {
        if self.has_recent_rows() {
            COMPACT_WIDTH_DIP
        } else if matches!(self.kind, PopupKind::App { .. }) {
            // Allow for Restore to previous display and Shift-modified close labels.
            APP_WIDTH_DIP
        } else {
            MENU_WIDTH_DIP
        }
    }

    pub fn desired_size(&self) -> NonZeroPhysicalSize {
        match &self.kind {
            PopupKind::Controls(_) => self.controls_size(),
            PopupKind::Tray(items) => self.tray_grid(items.len()).size,
            PopupKind::System | PopupKind::FileLocation(_) | PopupKind::App { .. } => {
                self.vertical_size(self.menu_width(), APP_ROW_DIP, self.entry_count())
            }
            PopupKind::Power => {
                self.vertical_size(POWER_WIDTH_DIP, POWER_ROW_DIP, self.entry_count())
            }
            PopupKind::Picker {
                style,
                entries,
                area,
            } => self.picker_page(*style, entries.len(), *area).size,
        }
    }

    pub fn has_recent_rows(&self) -> bool {
        matches!(&self.kind, PopupKind::App { entries, .. }
            if entries.first().is_some_and(|e| matches!(e.action, super::AppMenuAction::Recent { .. })))
    }

    /// Keep natural layout and selection indices stable while the window
    /// reveals whole rows or cards.
    pub fn set_viewport(&mut self, size: NonZeroPhysicalSize) {
        let viewport = (size != self.desired_size()).then_some(size);
        if self.viewport != viewport {
            self.hovered = None;
            self.viewport = viewport;
        }
    }

    pub(super) fn visible_entries(
        &self,
    ) -> impl Iterator<Item = (usize, PopupEntry<Asset>)> {
        let above = self
            .viewport
            .filter(|_| self.has_recent_rows())
            .map_or(0, |size| {
                self.desired_size().height().saturating_sub(size.height())
            });
        self.entries()
            .into_iter()
            .enumerate()
            .filter_map(move |(visual, mut entry)| {
                if let Some(size) = self.viewport {
                    // Recent documents are prepended above the original commands.
                    entry.bounds.origin.y = entry.bounds.min_y().checked_sub(above)?;
                    if entry.bounds.max_x() > size.width()
                        || entry.bounds.max_y() > size.height()
                    {
                        return None;
                    }
                }
                Some((self.offset + visual, entry))
            })
    }

    pub fn entries(&self) -> Vec<PopupEntry<Asset>> {
        match &self.kind {
            PopupKind::Controls(panel) => self.control_entries(panel),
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
            PopupKind::Picker {
                style,
                entries,
                area,
            } => self.picker_entries(
                *style,
                entries,
                &self.picker_page(*style, entries.len(), *area),
            ),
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
            PopupKind::Controls(_) => super::controls::CONTROLS.len(),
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
        page: &PickerPage,
    ) -> Vec<PopupEntry<Asset>> {
        let padding = self.scale.physical(PADDING_DIP);
        entries
            .iter()
            .skip(self.offset)
            .take(page.visible)
            .enumerate()
            .map(|(visual, entry)| {
                let index = self.offset + visual;
                let shift =
                    u32::try_from(visual).expect("bounded picker slot") * page.stride;
                let (bounds, preview, close) = match style {
                    WindowPickerStyle::Compact => {
                        let bounds = physical_rect(
                            page.side,
                            padding + shift,
                            page.width,
                            page.height,
                        );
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
                        let left = page.side + shift;
                        let bounds = physical_rect(left, padding, page.width, page.height);
                        let header = self.scale.physical(THUMBNAIL_HEADER_DIP);
                        let inset = self.scale.physical(4);
                        let preview = physical_rect(
                            left.saturating_add(inset),
                            padding.saturating_add(header),
                            page.width.saturating_sub(inset * 2),
                            page.height.saturating_sub(header + inset),
                        );
                        let close_size = self.scale.physical(24);
                        let close = physical_rect(
                            bounds.max_x().saturating_sub(close_size + inset),
                            bounds
                                .min_y()
                                .saturating_add(header.saturating_sub(close_size) / 2),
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

    fn picker_page(
        &self,
        style: WindowPickerStyle,
        count: usize,
        area: Option<NonZeroPhysicalSize>,
    ) -> PickerPage {
        let max_width = area.map_or(u32::MAX, NonZeroPhysicalSize::width);
        let max_height = area.map_or(u32::MAX, NonZeroPhysicalSize::height);
        let padding = self.scale.physical(PADDING_DIP);
        let gap = self.scale.physical(GAP_DIP);
        let (limit, width, height) = match style {
            WindowPickerStyle::Compact => (
                MAX_COMPACT_ROWS,
                self.scale
                    .physical(COMPACT_WIDTH_DIP)
                    .saturating_sub(2 * padding),
                self.scale.physical(COMPACT_ROW_DIP),
            ),
            WindowPickerStyle::Thumbnails => (
                MAX_THUMBNAIL_CARDS,
                self.scale.physical(THUMBNAIL_CARD_WIDTH_DIP),
                self.scale.physical(THUMBNAIL_CARD_HEIGHT_DIP),
            ),
        };
        // Reserve both arrow lanes on every scrolling page. DWM draws above
        // the surface, so an arrow over a preview would be clickable but hidden.
        for visible in (1..=count.clamp(1, limit)).rev() {
            let side = if visible < count {
                self.scale.physical(super::NAVIGATION_SIDE_DIP)
            } else {
                padding
            };
            let width = width.min(max_width.saturating_sub(2 * side));
            let height = height.min(max_height.saturating_sub(2 * padding));
            let (columns, rows, stride) = match style {
                WindowPickerStyle::Compact => (1, visible, height + gap),
                WindowPickerStyle::Thumbnails => (visible, 1, width + gap),
            };
            let span = |slots, edge| {
                let slots = u32::try_from(slots).expect("bounded picker slots");
                slots * edge + (slots - 1) * gap
            };
            let w = 2 * side + span(columns, width);
            let h = 2 * padding + span(rows, height);
            if w <= max_width && h <= max_height || visible == 1 {
                return PickerPage {
                    size: NonZeroPhysicalSize::new(
                        w.clamp(1, max_width),
                        h.clamp(1, max_height),
                    )
                    .expect("positive work area"),
                    visible,
                    side,
                    width,
                    height,
                    stride,
                };
            }
        }
        unreachable!("at least one picker slot")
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
        // Use the same rounded stride as hit testing so prepending recent rows
        // leaves the original commands anchored to the bottom of the viewport.
        let padding = self.scale.physical(PADDING_DIP);
        let bottom = match count.checked_sub(1) {
            Some(last) => self.vertical_row(last, width_dips, row_dips).max_y(),
            None => padding,
        };
        NonZeroPhysicalSize::new(self.scale.physical(width_dips), bottom + padding)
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
        self.visible_entries().find_map(|(index, entry)| {
            let close = entry.close.is_some_and(|bounds| bounds.contains(point));
            (close || entry.bounds.contains(point)).then_some(PopupHit {
                index,
                close,
                action: entry.action,
            })
        })
    }

    pub(super) fn picker_extent(&self) -> Option<(usize, usize)> {
        if let PopupKind::Tray(items) = &self.kind {
            return Some((super::tray::CAPACITY, items.len()));
        }
        let PopupKind::Picker {
            style,
            entries,
            area,
        } = &self.kind
        else {
            return None;
        };
        Some((
            self.picker_page(*style, entries.len(), *area).visible,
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
