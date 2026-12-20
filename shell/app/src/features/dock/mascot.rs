use std::path::Path;
use std::time::Instant;

use lotus_assets::{MascotPlayback, load_mascot_image};
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_ui::icon::RasterIcon;

use crate::presentation::visuals::DockIcon;

pub(super) struct Mascot {
    icon: DockIcon,
    playback: Option<MascotPlayback>,
}

impl Default for Mascot {
    fn default() -> Self {
        Self {
            icon: DockIcon::Embedded(EmbeddedIcon::LotusPixel),
            playback: None,
        }
    }
}

impl Mascot {
    pub(super) fn load(path: Option<&str>) -> Self {
        let Some(mascot) = path
            .map(Path::new)
            .and_then(|path| load_mascot_image(path).ok())
        else {
            return Self::default();
        };
        Self {
            icon: DockIcon::Raster(mascot.icon),
            playback: mascot.animation.and_then(MascotPlayback::new),
        }
    }

    pub(super) fn icon(&self) -> DockIcon {
        self.playback.as_ref().map_or_else(
            || self.icon.clone(),
            |playback| DockIcon::Raster(playback.current_frame().icon.clone()),
        )
    }

    pub(super) fn deadline(&mut self, visible: bool, now: Instant) -> Option<Instant> {
        self.playback.as_mut()?.deadline(visible, now)
    }

    pub(super) fn next_frame(&mut self, now: Instant) -> Option<RasterIcon> {
        let playback = self.playback.as_mut()?;
        if playback.advance_if_due(now) {
            return Some(playback.current_frame().icon.clone());
        }
        if playback.delay().is_none() {
            self.icon = DockIcon::Raster(playback.current_frame().icon.clone());
            self.playback = None;
        }
        None
    }
}
