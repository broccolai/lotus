use lotus_dock::popup::{LABEL_SIZE_DIP, RECENT_PREFIX, RECENT_TEXT_DIP};
use lotus_framework_core::typography::FAMILY;
use lotus_ui::theme::InterfaceFont;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_CLUSTER_METRICS, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteFactory5,
    IDWriteFontCollection, IDWriteTextFormat,
};
use windows::core::{HSTRING, Interface, Result, w};

use super::font::BundledFontCollection;
pub use super::surface::PopupSurface as ContextMenuCompositionSurfaceState;

/// Measure once on the originating worker. Never cache private text in the renderer.
pub(crate) fn recent_labels<'a>(
    font: &InterfaceFont,
    dpi: u32,
    rows: impl Iterator<Item = (usize, &'a str)>,
) -> Vec<(usize, String)> {
    let Ok(layout) = LabelLayout::new(font, dpi) else {
        return Vec::new();
    };
    let labels: Vec<_> = rows
        .filter_map(|(i, name)| Some((i, layout.fit(name)?)))
        .collect();
    // Two names may differ only inside the removed middle. Neither is safe to offer.
    labels
        .iter()
        .filter(|(_, name)| labels.iter().filter(|(_, other)| other == name).count() == 1)
        .cloned()
        .collect()
}

struct LabelLayout {
    factory: IDWriteFactory,
    format: IDWriteTextFormat,
    width: f32,
    _fonts: Option<BundledFontCollection>,
}

impl LabelLayout {
    #[allow(
        clippy::cast_precision_loss,
        reason = "Physical popup dimensions fit in f32"
    )]
    fn new(font: &InterfaceFont, dpi: u32) -> Result<Self> {
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let mut family = HSTRING::from(FAMILY);
        let mut bundled = true;
        if let InterfaceFont::System(name) = font {
            let candidate = HSTRING::from(name.as_ref());
            let mut collection = None;
            unsafe { factory.GetSystemFontCollection(&raw mut collection, false)? };
            if let Some(collection) = collection {
                let mut index = 0;
                let mut exists = windows::core::BOOL(0);
                unsafe {
                    collection.FindFamilyName(
                        &candidate,
                        &raw mut index,
                        &raw mut exists,
                    )?;
                }
                if exists.as_bool() {
                    family = candidate;
                    bundled = false;
                }
            }
        }
        let fonts = if bundled {
            Some(BundledFontCollection::create(
                &factory.cast::<IDWriteFactory5>()?,
            )?)
        } else {
            None
        };
        let scale = dpi as f32 / 96.0;
        let format = unsafe {
            factory.CreateTextFormat(
                &family,
                fonts
                    .as_ref()
                    .map(|fonts| -> &IDWriteFontCollection { fonts.collection() }),
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                LABEL_SIZE_DIP * scale,
                w!("en-us"),
            )?
        };
        unsafe { format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
        Ok(Self {
            factory,
            format,
            width: RECENT_TEXT_DIP as f32 * scale,
            _fonts: fonts,
        })
    }

    fn fits(&self, name: &str) -> Result<bool> {
        let text = format!("{RECENT_PREFIX}{name}")
            .encode_utf16()
            .collect::<Vec<_>>();
        let layout = unsafe {
            self.factory
                .CreateTextLayout(&text, &self.format, self.width, 1000.0)?
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&raw mut metrics)? };
        Ok(metrics.widthIncludingTrailingWhitespace <= self.width)
    }

    fn fit(&self, name: &str) -> Option<String> {
        if self.fits(name).ok()? {
            return Some(name.to_owned());
        }
        let text = name.encode_utf16().collect::<Vec<_>>();
        let layout = unsafe {
            self.factory
                .CreateTextLayout(&text, &self.format, self.width, 1000.0)
        }
        .ok()?;
        let mut clusters = vec![DWRITE_CLUSTER_METRICS::default(); text.len()];
        let mut count = 0;
        unsafe { layout.GetClusterMetrics(Some(&mut clusters), &raw mut count) }.ok()?;
        let mut boundaries = vec![0];
        for cluster in clusters.get(..count as usize)? {
            boundaries.push(boundaries.last()? + usize::from(cluster.length));
        }
        // Keep twice as much of the suffix. Remeasure each candidate because
        // shaping at the ellipsis can change glyph widths.
        let mut low = 1;
        let mut high = count as usize;
        let mut best = None;
        while low < high {
            let keep = low + (high - low) / 2;
            let head = keep / 3;
            let tail = count as usize - (keep - head);
            let prefix = String::from_utf16(text.get(..boundaries[head])?).ok()?;
            let suffix = String::from_utf16(text.get(boundaries[tail]..)?).ok()?;
            let candidate = format!("{prefix}…{suffix}");
            if self.fits(&candidate).ok()? {
                best = Some(candidate);
                low = keep + 1;
            } else {
                high = keep;
            }
        }
        let (_, extension) = name.rsplit_once('.')?;
        best.filter(|candidate| {
            candidate
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext == extension)
        })
    }
}
