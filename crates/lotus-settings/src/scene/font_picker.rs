use std::cmp::Ordering;

use lotus_core::settings::InterfaceFont;

use super::{
    SettingsAction, SettingsControl, SettingsKey, SettingsRect, SettingsScene, cycle_index,
    u32_index,
};

const ROW_HEIGHT: u32 = 40;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct FontPickerState {
    fonts: Vec<String>,
    filtered: Vec<usize>,
    query: String,
    selected: usize,
    first_row: usize,
}

impl FontPickerState {
    pub(super) fn show(&mut self, installed: Vec<String>, current: &InterfaceFont) {
        let mut fonts: Vec<_> = installed
            .into_iter()
            .filter_map(|name| match InterfaceFont::system(&name) {
                InterfaceFont::System(family) => Some(family),
                _ => None,
            })
            .collect();
        fonts.sort_by_cached_key(|name| name.to_lowercase());
        fonts.dedup_by(|left, right| left.to_lowercase() == right.to_lowercase());
        fonts.splice(
            0..0,
            [
                InterfaceFont::Segoe.label().to_owned(),
                InterfaceFont::Fraunces.label().to_owned(),
            ],
        );
        self.selected = fonts
            .iter()
            .position(|name| name.to_lowercase() == current.label().to_lowercase())
            .unwrap_or_default();
        self.filtered = (0..fonts.len()).collect();
        self.fonts = fonts;
        self.query.clear();
        self.first_row = self.selected;
    }

    pub(super) fn card(scene: &SettingsScene) -> SettingsRect {
        let viewport = scene.layout().content_viewport;
        let width = scene.scale(512).min(viewport.width);
        let height = scene.scale(504).min(viewport.height);
        SettingsRect {
            left: viewport.left + (viewport.width - width) / 2,
            top: viewport.top + (viewport.height - height) / 2,
            width,
            height,
        }
    }

    fn visible_rows(scene: &SettingsScene) -> usize {
        (Self::card(scene).height.saturating_sub(scene.scale(176))
            / scene.scale(ROW_HEIGHT).max(1)) as usize
    }

    fn maximum_scroll(&self, scene: &SettingsScene) -> usize {
        self.filtered
            .len()
            .saturating_sub(Self::visible_rows(scene))
    }

    fn first_visible(&self, scene: &SettingsScene) -> usize {
        self.first_row.min(self.maximum_scroll(scene))
    }

    pub(super) fn controls(
        &self,
        scene: &SettingsScene,
    ) -> Vec<(SettingsControl, SettingsRect)> {
        let card = Self::card(scene);
        let inset = scene.scale(24);
        let mut controls = vec![
            (
                SettingsControl::CloseFontPicker,
                SettingsRect {
                    left: card.left + card.width - inset - scene.scale(32),
                    top: card.top + scene.scale(16),
                    width: scene.scale(32),
                    height: scene.scale(32),
                },
            ),
            (
                SettingsControl::FontSearch,
                SettingsRect {
                    left: card.left + inset,
                    top: card.top + scene.scale(76),
                    width: card.width.saturating_sub(inset * 2),
                    height: scene.scale(44),
                },
            ),
        ];
        for (row, &index) in self
            .filtered
            .iter()
            .skip(self.first_visible(scene))
            .take(Self::visible_rows(scene))
            .enumerate()
        {
            controls.push((
                SettingsControl::FontRow(index),
                SettingsRect {
                    left: card.left + inset,
                    top: card.top
                        + scene.scale(152)
                        + u32_index(row) * scene.scale(ROW_HEIGHT),
                    width: card.width.saturating_sub(inset * 2 + scene.scale(16)),
                    height: scene.scale(ROW_HEIGHT),
                },
            ));
        }
        controls
    }

    pub(super) fn hit_test(
        &self,
        scene: &SettingsScene,
        x: u32,
        y: u32,
    ) -> Option<SettingsControl> {
        self.controls(scene)
            .into_iter()
            .find(|(_, bounds)| bounds.contains(x, y))
            .map(|(control, _)| control)
            .or_else(|| {
                (!Self::card(scene).contains(x, y))
                    .then_some(SettingsControl::CloseFontPicker)
            })
    }

    pub(super) fn append_query(&mut self, text: &str) -> bool {
        let addition: String = text
            .chars()
            .filter(|character| !character.is_control())
            .take(128_usize.saturating_sub(self.query.chars().count()))
            .collect();
        if addition.is_empty() {
            return false;
        }
        self.query.push_str(&addition);
        self.refilter();
        true
    }

    pub(super) fn backspace(&mut self) -> bool {
        if self.query.pop().is_none() {
            return false;
        }
        self.refilter();
        true
    }

    fn refilter(&mut self) {
        let query = self.query.to_lowercase();
        self.filtered = self
            .fonts
            .iter()
            .enumerate()
            .filter(|(_, font)| font.to_lowercase().contains(&query))
            .map(|(index, _)| index)
            .collect();
        self.selected = 0;
        self.first_row = 0;
    }

    pub(super) fn move_selection(&mut self, down: bool, scene: &SettingsScene) -> bool {
        if self.filtered.is_empty() {
            return false;
        }
        self.selected = if down {
            self.selected.saturating_add(1)
        } else {
            self.selected.saturating_sub(1)
        }
        .min(self.filtered.len() - 1);
        self.reveal_selection(scene);
        true
    }

    pub(super) fn reveal_selection(&mut self, scene: &SettingsScene) {
        let rows = Self::visible_rows(scene).max(1);
        self.first_row = self.first_visible(scene).min(self.selected);
        if self.selected >= self.first_row + rows {
            self.first_row = self.selected + 1 - rows;
        }
    }

    pub(super) fn selected_control(&self) -> Option<SettingsControl> {
        self.filtered
            .get(self.selected)
            .copied()
            .map(SettingsControl::FontRow)
    }

    pub(super) fn selected_font(&self) -> Option<InterfaceFont> {
        self.filtered
            .get(self.selected)
            .and_then(|index| self.fonts.get(*index))
            .map(|font| InterfaceFont::system(font))
    }

    pub(super) fn scroll(&mut self, direction: i32, scene: &SettingsScene) -> bool {
        let current = self.first_visible(scene);
        let next = match direction.cmp(&0) {
            Ordering::Greater => current.saturating_add(3).min(self.maximum_scroll(scene)),
            Ordering::Less => current.saturating_sub(3),
            Ordering::Equal => current,
        };
        self.set_first_row(next, scene)
    }

    fn set_first_row(&mut self, next: usize, scene: &SettingsScene) -> bool {
        let previous = (self.first_visible(scene), self.selected);
        self.first_row = next;
        let last = next
            .saturating_add(Self::visible_rows(scene).max(1))
            .min(self.filtered.len())
            .saturating_sub(1);
        self.selected = self.selected.clamp(next, last.max(next));
        previous != (next, self.selected)
    }

    pub(super) fn scrollbar(
        &self,
        scene: &SettingsScene,
    ) -> Option<(SettingsRect, SettingsRect)> {
        let maximum = u32_index(self.maximum_scroll(scene));
        if maximum == 0 {
            return None;
        }
        let card = Self::card(scene);
        let rows = u32_index(Self::visible_rows(scene));
        let track = SettingsRect {
            left: card.left + card.width - scene.scale(36),
            top: card.top + scene.scale(152),
            width: scene.scale(12),
            height: rows * scene.scale(ROW_HEIGHT),
        };
        let height = (track.height * rows / u32_index(self.filtered.len()).max(1))
            .max(scene.scale(24))
            .min(track.height);
        let top = track.top
            + (track.height - height) * u32_index(self.first_visible(scene)) / maximum;
        Some((
            track,
            SettingsRect {
                top,
                height,
                ..track
            },
        ))
    }

    pub(super) fn drag_scroll(&mut self, y: i32, grab: u32, scene: &SettingsScene) -> bool {
        let Some((track, thumb)) = self.scrollbar(scene) else {
            return false;
        };
        let travel = track.height.saturating_sub(thumb.height);
        if travel == 0 {
            return false;
        }
        let offset = (i64::from(y) - i64::from(grab) - i64::from(track.top))
            .clamp(0, i64::from(travel));
        let maximum = u64::from(u32_index(self.maximum_scroll(scene)));
        let next = usize::try_from(
            (u64::try_from(offset).unwrap_or_default() * maximum + u64::from(travel / 2))
                / u64::from(travel),
        )
        .unwrap_or_default();
        self.set_first_row(next, scene)
    }

    pub(super) fn query(&self) -> &str {
        &self.query
    }
    pub(super) fn fonts(&self) -> &[String] {
        &self.fonts
    }
    pub(super) fn filtered(&self) -> &[usize] {
        &self.filtered
    }
}

impl SettingsScene {
    pub(super) fn reconcile_font_focus(&mut self, picker: &FontPickerState) {
        if matches!(self.focused, Some(SettingsControl::FontRow(_))) {
            self.focused = picker
                .selected_control()
                .or(Some(SettingsControl::FontSearch));
        }
    }
    pub fn show_font_picker(&mut self, fonts: Vec<String>) {
        if self.update_prompt.is_some() || self.onboarding.step().is_some() {
            return;
        }
        let mut picker = self.font_picker.take().unwrap_or_default();
        picker.show(fonts, &self.draft.value().interface_font);
        picker.reveal_selection(self);
        self.font_picker = Some(picker);
        self.hovered = None;
        self.focused = Some(SettingsControl::FontSearch);
    }

    pub fn font_picker_open(&self) -> bool {
        self.font_picker.is_some()
    }

    pub(super) fn font_picker_state(&self) -> Option<&FontPickerState> {
        self.font_picker.as_ref()
    }

    pub fn close_font_picker(&mut self) -> bool {
        let was_open = self.font_picker.take().is_some();
        if was_open {
            self.hovered = None;
            self.focused = Some(SettingsControl::InterfaceFont);
        }
        was_open
    }

    pub fn append_font_query(&mut self, text: &str) -> bool {
        let Some(picker) = self.font_picker.as_mut() else {
            return false;
        };
        let changed = picker.append_query(text);
        if changed {
            self.focused = Some(SettingsControl::FontSearch);
            self.hovered = None;
        }
        changed
    }

    pub fn backspace_font_query(&mut self) -> bool {
        let Some(picker) = self.font_picker.as_mut() else {
            return false;
        };
        let changed = picker.backspace();
        if changed {
            self.focused = Some(SettingsControl::FontSearch);
            self.hovered = None;
        }
        changed
    }

    pub(super) fn font_picker_key(&mut self, key: SettingsKey) -> SettingsAction {
        self.focus_visible = true;
        match key {
            SettingsKey::Escape => {
                self.close_font_picker();
                SettingsAction::RefreshPresentation
            }
            SettingsKey::Up | SettingsKey::Down => {
                let Some(mut picker) = self.font_picker.take() else {
                    return SettingsAction::None;
                };
                if matches!(self.focused, Some(SettingsControl::FontRow(_))) {
                    picker.move_selection(key == SettingsKey::Down, self);
                } else {
                    picker.reveal_selection(self);
                }
                self.focused = picker
                    .selected_control()
                    .or(Some(SettingsControl::FontSearch));
                self.font_picker = Some(picker);
                self.hovered = None;
                SettingsAction::RefreshPresentation
            }
            SettingsKey::Activate => {
                if self.focused == Some(SettingsControl::CloseFontPicker) {
                    self.close_font_picker();
                    return SettingsAction::RefreshPresentation;
                }
                let Some(font) = self
                    .font_picker
                    .as_ref()
                    .and_then(FontPickerState::selected_font)
                else {
                    return SettingsAction::None;
                };
                let changed = font != self.draft.value().interface_font;
                self.draft.set_interface_font(font);
                self.close_font_picker();
                if changed {
                    SettingsAction::Changed
                } else {
                    SettingsAction::RefreshPresentation
                }
            }
            SettingsKey::Tab | SettingsKey::ReverseTab => {
                let Some(mut picker) = self.font_picker.take() else {
                    return SettingsAction::None;
                };
                let mut controls = vec![SettingsControl::FontSearch];
                controls.extend(picker.selected_control());
                controls.push(SettingsControl::CloseFontPicker);
                let current = controls
                    .iter()
                    .position(|control| Some(*control) == self.focused)
                    .unwrap_or_default();
                self.focused = Some(
                    controls[cycle_index(
                        current,
                        controls.len(),
                        key == SettingsKey::ReverseTab,
                    )],
                );
                picker.reveal_selection(self);
                self.font_picker = Some(picker);
                self.hovered = None;
                SettingsAction::RefreshPresentation
            }
            SettingsKey::Left | SettingsKey::Right => SettingsAction::None,
        }
    }
}

#[cfg(test)]
mod tests;
