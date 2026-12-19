mod zone;

use lotus_core::settings::{DockSettings, DockZone};
use lotus_media::MediaHitTarget;
use lotus_ui::frame::FramePass;
use lotus_windows::WindowHandle;
use lotus_windows::graphics::{DeviceState, GraphicsDevice};
use lotus_windows::window::{DockWindow, StatusEvent, StatusWindow};

use self::zone::StatusZone;
use crate::app::AppError;
use crate::app::visuals::{MediaItem, SystemStatusKind};

#[derive(Clone, Copy)]
pub(super) enum ZoneAction {
    Media(MediaHitTarget),
    Status(SystemStatusKind),
}

pub(super) struct StatusRuntime {
    zones: [StatusZone; 2],
}

impl StatusRuntime {
    pub(super) fn status_owner(&self) -> Option<WindowHandle> {
        self.zones.iter().find_map(StatusZone::status_owner)
    }

    pub(super) fn diagnostic_surface_masks(&self) -> (bool, bool, bool) {
        self.zones
            .iter()
            .fold((false, false, false), |state, zone| {
                let masks = zone.diagnostic_state();
                (state.0 || masks.0, state.1 || masks.1, state.2 || masks.2)
            })
    }

    pub(super) fn new(
        windows: [StatusWindow; 2],
        settings: &DockSettings,
    ) -> Result<Self, AppError> {
        let [status, media] = windows;
        let zones = [
            StatusZone::new(status, settings)?,
            StatusZone::new(media, settings)?,
        ];
        Ok(Self { zones })
    }

    pub(super) fn sync(
        &mut self,
        dock: &DockWindow,
        settings: &DockSettings,
        media: Option<&MediaItem>,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let occupied = occupied_external_zones(settings, media.is_some());
        for (zone, placement) in self.zones.iter_mut().zip(occupied) {
            zone.sync(dock, placement, settings, media, graphics)?;
        }
        Ok(())
    }

    pub(super) fn sync_media(
        &mut self,
        dock: &DockWindow,
        settings: &DockSettings,
        media: Option<&MediaItem>,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let occupied = occupied_external_zones(settings, media.is_some());
        for (zone, placement) in self.zones.iter_mut().zip(occupied) {
            if !zone.update_media(placement, settings.media_zone, media) {
                zone.sync(dock, placement, settings, media, graphics)?;
            }
        }
        Ok(())
    }

    pub(super) fn set_visible(&self, dock_visible: bool) {
        for zone in &self.zones {
            zone.set_visible(dock_visible);
        }
    }

    pub(super) fn set_auto_hidden(&self, hidden: bool) {
        for zone in &self.zones {
            zone.set_auto_hidden(hidden);
        }
    }

    pub(super) fn set_auto_hide_progress(&mut self, progress: f32) -> Result<(), AppError> {
        for zone in &mut self.zones {
            zone.set_auto_hide_progress(progress)?;
        }
        Ok(())
    }

    pub(super) fn pointer_in_reveal_corridor(&self) -> Result<bool, AppError> {
        for zone in &self.zones {
            if zone.pointer_in_reveal_corridor()? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn set_fullscreen_occluded(
        &mut self,
        occluded: bool,
    ) -> Result<(), AppError> {
        for zone in &mut self.zones {
            zone.set_fullscreen_occluded(occluded)?;
        }
        Ok(())
    }

    pub(super) fn refresh(&mut self, settings: &DockSettings) {
        for zone in &mut self.zones {
            zone.refresh(settings);
        }
    }

    pub(super) fn drain_events_up_to(&mut self, limit: usize) -> Vec<(usize, StatusEvent)> {
        let mut events = Vec::with_capacity(limit);
        for (index, zone) in self.zones.iter_mut().enumerate() {
            let remaining = limit.saturating_sub(events.len());
            if remaining == 0 {
                break;
            }
            events.extend(
                zone.drain_events_up_to(remaining)
                    .map(|event| (index, event)),
            );
        }
        events
    }

    pub(super) fn has_pending_events(&self) -> bool {
        self.zones.iter().any(StatusZone::has_pending_events)
    }

    pub(super) fn handle_event(
        &mut self,
        zone_index: usize,
        event: StatusEvent,
        dock: &DockWindow,
        settings: &DockSettings,
        media: Option<&MediaItem>,
        graphics: &mut DeviceState,
    ) -> Result<Option<(ZoneAction, WindowHandle)>, AppError> {
        let Some(zone) = self.zones.get_mut(zone_index) else {
            return Ok(None);
        };
        zone.handle_event(event, dock, settings, media, graphics)
    }

    pub(super) fn render_frame(
        &mut self,
        pass: &mut FramePass,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        for zone in &mut self.zones {
            zone.render_frame(pass, graphics)?;
        }
        Ok(())
    }

    pub(super) fn invalidate(&mut self) {
        for zone in &mut self.zones {
            zone.invalidate();
        }
    }

    pub(super) fn recover_surfaces(
        &mut self,
        device: &GraphicsDevice,
    ) -> Result<(), AppError> {
        for zone in &mut self.zones {
            zone.recover_surface(device)?;
        }
        Ok(())
    }
}

fn occupied_external_zones(
    settings: &DockSettings,
    media_present: bool,
) -> [Option<DockZone>; 2] {
    // Keep the status HWND stable when a media session starts or stops to its left.
    // A shared zone renders both sets of controls in the status window.
    let status = (settings.show_system_status
        && has_status_items(settings)
        && settings.system_status_zone != settings.dock_zone)
        .then_some(settings.system_status_zone);
    let media = (media_present
        && settings.show_media_controls
        && settings.media_zone != settings.dock_zone
        && Some(settings.media_zone) != status)
        .then_some(settings.media_zone);
    [status, media]
}

fn has_status_items(settings: &DockSettings) -> bool {
    settings.show_volume_status
        || settings.show_hdr_status
        || settings.show_network_status
        || settings.show_background_apps_status
        || settings.show_date_time_status
}
