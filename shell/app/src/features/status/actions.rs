use lotus_windows::WindowHandle;
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::{DockWindow, PointerEvent, StatusEvent};

use crate::ShellRuntime;
use crate::error::AppError;
use crate::features::dock::DockRuntime;
use crate::features::status::ZoneAction;

impl ShellRuntime {
    pub(crate) fn refresh_status(&mut self) {
        self.status.refresh(&self.applied);
    }

    pub(crate) fn sync_status(
        &mut self,
        dock: &DockWindow,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.status
            .sync(dock, &self.applied, dock_model.media(), graphics)
    }

    pub(crate) fn apply_status_reveal(
        &mut self,
        frame: lotus_dock::auto_hide::Reveal,
    ) -> Result<(), AppError> {
        self.status.apply_reveal(frame)
    }

    pub(crate) fn status_contains_pointer(
        &self,
        pointer: lotus_windows::window::DockPointer,
    ) -> bool {
        self.status.contains_pointer(pointer)
    }

    pub(crate) fn set_status_fullscreen_occluded(
        &mut self,
        occluded: bool,
    ) -> Result<(), AppError> {
        self.status.set_fullscreen_occluded(occluded)
    }

    pub(crate) fn drain_status_events_up_to(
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
                &self.applied,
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

    pub(crate) fn activate_zone(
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
            ZoneAction::Status(kind, shift_held) => {
                let outcome = self.activate_status(kind, owner, shift_held, graphics)?;
                if outcome.advanced_color_changed {
                    dock_model.advanced_color_changed();
                    self.status.refresh(&self.applied);
                }
            }
        }
        Ok(())
    }
}
