//! Custom theme drafts shared by hosts with different popup and persistence lifecycles.

use super::{
    ColorPopover, CustomEvent, CustomTheme, Event, ThemeDraft, ThemeSelection, custom_panel,
};
use crate::popup::Panel;

/// A finished draft requests an app action. The host owns saving and dismissal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeEdit {
    Apply(CustomTheme),
    Cancel,
}

#[derive(Default)]
pub struct ThemeEditor {
    draft: Option<ThemeDraft>,
}

impl ThemeEditor {
    /// Handle the theme controls from an Appearance page whose popup is owned by this editor.
    /// Returns a selection to commit only when the user selects a preset, applies Custom,
    /// or restores defaults. The host handles any additional Appearance controls.
    pub fn edit_selection(
        &mut self,
        selection: ThemeSelection,
        event: Event,
    ) -> Option<ThemeSelection> {
        match event {
            Event::Theme(choice) => {
                self.dismiss();
                Some(selection.select(choice))
            }
            Event::EditCustom => {
                if self.is_open() {
                    self.dismiss();
                } else {
                    self.begin(selection);
                }
                None
            }
            Event::Custom(event) => match self.update(event) {
                Some(ThemeEdit::Apply(custom)) => {
                    Some(ThemeSelection::apply_custom(custom))
                }
                Some(ThemeEdit::Cancel) | None => None,
            },
            Event::RestoreDefaults => {
                self.dismiss();
                Some(ThemeSelection::default())
            }
            _ => None,
        }
    }

    /// Seed the editor once when its popup opens.
    pub fn begin(&mut self, selection: ThemeSelection) {
        self.draft
            .get_or_insert_with(|| ThemeDraft::new(selection.editor_seed()));
    }

    pub fn dismiss(&mut self) {
        self.draft = None;
    }

    pub const fn is_open(&self) -> bool {
        self.draft.is_some()
    }

    pub fn preview(&self) -> Option<CustomTheme> {
        self.draft.as_ref().map(ThemeDraft::preview)
    }

    pub fn update(&mut self, event: CustomEvent) -> Option<ThemeEdit> {
        let draft = self.draft.as_mut()?;
        let result = match event {
            CustomEvent::Apply => draft.resolved().map(ThemeEdit::Apply),
            CustomEvent::Cancel => Some(ThemeEdit::Cancel),
            edit => {
                draft.edit(edit);
                None
            }
        };
        if result.is_some() {
            self.dismiss();
        }
        result
    }

    pub(super) const fn popover(&self, anchor: &'static str) -> ColorPopover {
        ColorPopover {
            anchor,
            open: self.is_open(),
        }
    }

    /// Use the same anchor in the Appearance view and the popup host.
    pub fn panel<M: Clone + 'static>(
        &self,
        anchor: &'static str,
        map: impl Fn(CustomEvent) -> M + 'static,
    ) -> Option<Panel<'static, M>> {
        self.draft
            .as_ref()
            .map(|draft| custom_panel(anchor, draft, map))
    }
}
