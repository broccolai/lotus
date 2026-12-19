use lotus_core::module::ModuleId;
use lotus_core::settings::DockSettings;
use lotus_windows::WindowHandle;
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::{DockWindow, PointerEvent, StatusEvent};

use super::{ModuleHost, PresentationChange};
use crate::app::AppError;
use crate::app::dock::DockRuntime;
use crate::app::status::ZoneAction;

impl ModuleHost {
    pub(in crate::app) fn refresh_status(&mut self, settings: &DockSettings) {
        self.status.refresh(settings);
    }

    pub(in crate::app) fn refresh_media(&mut self, dock_model: &mut DockRuntime) -> bool {
        if self.lifecycle.is_enabled(ModuleId::Media) {
            self.media.refresh(dock_model)
        } else {
            self.media.drain(dock_model)
        }
    }

    pub(in crate::app) fn drain_media(
        &mut self,
        dock: &DockWindow,
        model: &mut DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<PresentationChange, AppError> {
        if !self.media.drain(model) || self.lifecycle.is_setup() {
            return Ok(PresentationChange::None);
        }
        let settings = model.settings();
        if settings.media_zone == settings.dock_zone {
            return Ok(PresentationChange::Dock);
        }
        self.status
            .sync_media(dock, settings, model.media(), graphics)?;
        Ok(PresentationChange::Frame)
    }

    pub(in crate::app) fn set_status_visible(&mut self, visible: bool) {
        self.status.set_visible(visible);
    }

    pub(in crate::app) fn set_status_auto_hidden(&mut self, hidden: bool) {
        self.status.set_auto_hidden(hidden);
    }

    pub(in crate::app) fn set_status_auto_hide_progress(
        &mut self,
        progress: f32,
    ) -> Result<(), AppError> {
        self.status.set_auto_hide_progress(progress)
    }

    pub(in crate::app) fn pointer_in_status_reveal_corridor(
        &self,
    ) -> Result<bool, AppError> {
        self.status.pointer_in_reveal_corridor()
    }

    pub(in crate::app) fn set_status_fullscreen_occluded(
        &mut self,
        occluded: bool,
    ) -> Result<(), AppError> {
        self.status.set_fullscreen_occluded(occluded)
    }

    pub(in crate::app) fn drain_status_events_up_to(
        &mut self,
        dock: &DockWindow,
        dock_model: &mut DockRuntime,
        graphics: &mut DeviceState,
        limit: usize,
    ) -> Result<usize, AppError> {
        let events = self.status.drain_events_up_to(limit);
        let drained = events.len();
        for (zone, event) in events {
            if matches!(
                event,
                StatusEvent::Pointer(PointerEvent::LeftButtonPressed { .. })
            ) {
                self.hide_launcher();
            }
            match self.status.handle_event(
                zone,
                event,
                dock,
                dock_model.settings(),
                dock_model.media(),
                graphics,
            ) {
                Ok(Some((action, owner))) => {
                    self.activate_zone(action, owner, dock_model, graphics)?;
                }
                Ok(None) => {}
                Err(error) if error.defer_for_graphics_recovery(graphics) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(drained)
    }

    pub(in crate::app) fn activate_zone(
        &mut self,
        action: ZoneAction,
        owner: WindowHandle,
        dock_model: &mut DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        match action {
            ZoneAction::Media(target) => {
                self.media.activate(target, dock_model, owner);
            }
            ZoneAction::Status(kind) => {
                let outcome = self.activate_status(kind, owner, graphics)?;
                if outcome.advanced_color_changed {
                    dock_model.advanced_color_changed();
                    self.status.refresh(dock_model.settings());
                }
            }
        }
        Ok(())
    }
}
