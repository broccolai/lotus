use std::collections::BTreeSet;

use lotus_settings_protocol::{APP_THUMBNAIL_SIDE, AppThumbnail, AppThumbnails};
use lotus_ui::icon::RasterIcon;
use lotus_windows::assets::icon_hydrator::HydratedSettingsIcon;

#[derive(Default)]
pub(super) struct ThumbnailBatch {
    revision: u64,
    pending: BTreeSet<u64>,
    items: Vec<AppThumbnail>,
}

impl ThumbnailBatch {
    pub(super) const fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn begin(&mut self) -> u64 {
        self.revision += 1;
        self.pending.clear();
        self.items.clear();
        self.revision
    }

    pub(super) fn expect(&mut self, key: u64) {
        self.pending.insert(key);
    }

    pub(super) fn receive(&mut self, row: u64, result: HydratedSettingsIcon) {
        if result.settings_revision != self.revision
            || result.pixel_size != APP_THUMBNAIL_SIDE
            || !self.pending.remove(&row)
        {
            return;
        }
        if let Some(icon) = result.icon
            && let Some(thumbnail) = encode(row, &icon)
        {
            self.items.push(thumbnail);
        }
    }

    pub(super) fn drain(&mut self) -> Option<AppThumbnails> {
        (!self.items.is_empty()).then(|| AppThumbnails {
            revision: self.revision,
            items: std::mem::take(&mut self.items),
        })
    }
}

fn encode(key: u64, icon: &RasterIcon) -> Option<AppThumbnail> {
    let rgba = icon
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[blue, green, red, alpha]| {
            [
                unpremultiply(red, alpha),
                unpremultiply(green, alpha),
                unpremultiply(blue, alpha),
                alpha,
            ]
        })
        .collect::<Vec<_>>();
    AppThumbnail::new(key, icon.width(), icon.height(), &rgba)
}

fn unpremultiply(channel: u8, alpha: u8) -> u8 {
    if alpha == 0 {
        return 0;
    }
    let alpha = u16::from(alpha);
    let scaled = (u16::from(channel) * 255 + alpha / 2) / alpha;
    u8::try_from(scaled).unwrap_or(u8::MAX)
}
