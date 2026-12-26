use lotus_dock::popup::Control;
use lotus_windows::desktop::{NotificationArea, SystemCommand};
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::{PopupAlignment, SignedPoint};

use super::{ContextMenuRuntime, ContextMenuScene, PopupOwner, PopupSession};
use crate::ShellRuntime;
use crate::applications::launch;
use crate::error::AppError;

impl ContextMenuRuntime {
    pub(crate) fn open_controls(
        &mut self,
        anchor: SignedPoint,
        tray: &NotificationArea,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let scene = ContextMenuScene::controls(self.surface.dpi())
            .ok_or(AppError::InvalidContextMenuScene)?;
        self.show_scene(
            scene,
            PopupSession {
                owner: PopupOwner::Dock,
                anchor,
                alignment: PopupAlignment::End,
            },
            graphics,
        )?;
        self.volume = Some(tray.volume_request(None));
        Ok(())
    }

    pub(super) fn poll_volume(&mut self) -> bool {
        let Some(&reading) = self.volume.as_ref().and_then(|slot| slot.get()) else {
            return false;
        };
        self.volume = None;
        self.scene.update_volume(reading);
        self.invalidate();
        true
    }
}

impl ShellRuntime {
    pub(super) fn execute_control(&mut self, control: Control) {
        let (command, operation) = match control {
            Control::Volume(action) => {
                if let Some(tray) = self.desktop.tray() {
                    self.context_menu.volume = Some(tray.volume_request(Some(action)));
                }
                return;
            }
            Control::Mixer => (SystemCommand::VolumeMixer, "open Volume Mixer"),
        };
        if let Err(error) = launch::launch_system(command, operation) {
            launch::report_failure(operation, &error);
        }
    }
}
