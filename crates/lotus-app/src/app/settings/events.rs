use lotus_settings::scene::SettingsAction;
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::{SettingsEvent, SettingsKey};

use super::SettingsRuntime;
use crate::app::AppError;

#[derive(Default)]
pub(in crate::app) struct SettingsInteraction {
    pub(in crate::app) previews: ApplicationPreviewRefresh,
    pub(in crate::app) command: Option<SettingsCommand>,
}

#[derive(Default)]
pub(in crate::app) enum ApplicationPreviewRefresh {
    #[default]
    None,
    Reload,
    Hydrate,
}

pub(in crate::app) enum SettingsCommand {
    PasteQuery,
    Action(SettingsAction),
}

impl SettingsInteraction {
    fn action(action: SettingsAction) -> Self {
        let command = match action {
            SettingsAction::None => None,
            action => Some(SettingsCommand::Action(action)),
        };
        Self {
            command,
            ..Self::default()
        }
    }

    fn refresh(previews: ApplicationPreviewRefresh) -> Self {
        Self {
            previews,
            ..Self::default()
        }
    }
}

impl SettingsRuntime {
    pub(in crate::app) fn handle_event(
        &mut self,
        event: SettingsEvent,
        graphics: &mut DeviceState,
    ) -> Result<SettingsInteraction, AppError> {
        let action = match event {
            SettingsEvent::Resized { width, height } => {
                self.resize(graphics, width, height)?;
                return Ok(SettingsInteraction::refresh(
                    ApplicationPreviewRefresh::Hydrate,
                ));
            }
            SettingsEvent::DpiChanged { dpi } => {
                self.set_dpi(dpi);
                self.invalidate();
                return Ok(SettingsInteraction::refresh(
                    ApplicationPreviewRefresh::Hydrate,
                ));
            }
            SettingsEvent::RenderRequested => {
                self.invalidate();
                return Ok(SettingsInteraction::default());
            }
            SettingsEvent::PointerMoved { x, y } => {
                return Ok(self
                    .pointer_moved(x, y)
                    .map_or_else(SettingsInteraction::default, |action| {
                        self.interaction_for_action(action)
                    }));
            }
            SettingsEvent::PointerLeft => {
                self.pointer_left();
                return Ok(SettingsInteraction::default());
            }
            SettingsEvent::PointerPressed { x, y } => {
                return Ok(u32::try_from(x)
                    .ok()
                    .zip(u32::try_from(y).ok())
                    .and_then(|(x, y)| self.pointer_pressed(x, y))
                    .map_or_else(SettingsInteraction::default, |action| {
                        self.interaction_for_action(action)
                    }));
            }
            SettingsEvent::PointerReleased { x, y } => {
                return Ok(self
                    .pointer_released(x, y)
                    .map_or_else(SettingsInteraction::default, |action| {
                        self.interaction_for_action(action)
                    }));
            }
            SettingsEvent::PointerCancelled => {
                self.pointer_cancelled();
                return Ok(SettingsInteraction::default());
            }
            SettingsEvent::Scroll { direction } => {
                return Ok(if self.scrolled(direction) {
                    SettingsInteraction::refresh(ApplicationPreviewRefresh::Hydrate)
                } else {
                    SettingsInteraction::default()
                });
            }
            SettingsEvent::TextInput(character) => {
                return Ok(self.text_input(character));
            }
            SettingsEvent::KeyPressed(SettingsKey::Backspace) => {
                return Ok(self.backspace_input());
            }
            SettingsEvent::KeyPressed(SettingsKey::Paste) => {
                return Ok(if self.query_editable() {
                    SettingsInteraction {
                        command: Some(SettingsCommand::PasteQuery),
                        ..SettingsInteraction::default()
                    }
                } else {
                    SettingsInteraction::default()
                });
            }
            SettingsEvent::CloseRequested => SettingsAction::Close,
            SettingsEvent::KeyPressed(key) => self.translated_key(key),
        };
        Ok(self.interaction_for_action(action))
    }

    fn interaction_for_action(&mut self, action: SettingsAction) -> SettingsInteraction {
        match action {
            SettingsAction::Changed
                if self.page_is_apps() && self.applications_are_empty() =>
            {
                SettingsInteraction::refresh(ApplicationPreviewRefresh::Reload)
            }
            SettingsAction::Changed if self.page_is_apps() => {
                SettingsInteraction::refresh(ApplicationPreviewRefresh::Hydrate)
            }
            SettingsAction::Reverted | SettingsAction::OpenApplications => {
                SettingsInteraction::refresh(ApplicationPreviewRefresh::Reload)
            }
            SettingsAction::Changed => {
                self.clear_icon_caches();
                SettingsInteraction::action(action)
            }
            action => SettingsInteraction::action(action),
        }
    }

    pub(in crate::app) fn paste_query(&mut self, clipboard: &str) -> bool {
        if !self.query_editable() {
            return false;
        }
        if self.scene.font_picker_open() {
            let changed = self.scene.append_font_query(clipboard);
            if changed {
                self.invalidate();
            }
            return changed;
        }
        if !self.page_is_apps() {
            return false;
        }
        let pasted = clipboard
            .chars()
            .filter(|character| !character.is_control())
            .collect::<String>();
        !pasted.is_empty()
            && self.update_query(&format!("{}{pasted}", self.application_query()))
    }

    fn query_editable(&self) -> bool {
        self.scene.update_prompt().is_none()
            && (self.scene.font_picker_open() || self.page_is_apps())
    }

    fn text_input(&mut self, character: char) -> SettingsInteraction {
        if !self.query_editable() || character.is_control() {
            return SettingsInteraction::default();
        }
        if self.scene.font_picker_open() {
            if self.scene.append_font_query(&character.to_string()) {
                self.invalidate();
            }
        } else if self.append_query(character) {
            return SettingsInteraction::refresh(ApplicationPreviewRefresh::Hydrate);
        }
        SettingsInteraction::default()
    }

    fn backspace_input(&mut self) -> SettingsInteraction {
        if !self.query_editable() {
            return SettingsInteraction::default();
        }
        if self.scene.font_picker_open() {
            if self.scene.backspace_font_query() {
                self.invalidate();
            }
        } else if self.remove_query() {
            return SettingsInteraction::refresh(ApplicationPreviewRefresh::Hydrate);
        }
        SettingsInteraction::default()
    }

    fn append_query(&mut self, character: char) -> bool {
        !character.is_control()
            && self.page_is_apps()
            && self.update_query(&format!("{}{character}", self.application_query()))
    }

    fn remove_query(&mut self) -> bool {
        if !self.page_is_apps() {
            return false;
        }
        let mut query = self.application_query().to_owned();
        let _ = query.pop();
        self.update_query(&query)
    }

    fn update_query(&mut self, query: &str) -> bool {
        let changed = self.set_application_query(query);
        if changed {
            self.invalidate();
        }
        changed
    }
}
