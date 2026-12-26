use std::collections::HashMap;
use std::num::NonZeroU32;

use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_ui::theme::Color;
use resvg::usvg;
use thiserror::Error;
use tiny_skia::{Pixmap, Transform};

use crate::diagnostics::responsiveness::CacheClass;
use crate::graphics::resource_cache::BoundedResourceCache;

const LOTUS_PIXEL_SVG: &[u8] = include_bytes!("../../assets/ui/lotus-pixel.svg");
const MAX_RASTER_DIMENSION: u32 = 4_096;
const SVG_RASTER_CACHE_BYTES: usize = 2 * 1024 * 1024;

macro_rules! solid {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../../presentation/assets/iconaut/",
            $name,
            ".svg"
        ))
    };
}

const EMBEDDED_ICONS: &[(EmbeddedIcon, &[u8])] = &[
    (EmbeddedIcon::LotusPixel, LOTUS_PIXEL_SVG),
    (EmbeddedIcon::Calculator, solid!("calculator")),
    (EmbeddedIcon::Power, solid!("power")),
    (EmbeddedIcon::Volume, solid!("volume")),
    (EmbeddedIcon::Muted, solid!("volume-mute")),
    (EmbeddedIcon::Mixer, solid!("sliders")),
    (EmbeddedIcon::Network, solid!("wifi")),
    (EmbeddedIcon::Ethernet, solid!("router")),
    (EmbeddedIcon::Settings, solid!("settings")),
    (EmbeddedIcon::Tray, solid!("layout-grid")),
    (EmbeddedIcon::Dismiss, solid!("close")),
    (EmbeddedIcon::Desktop, solid!("desktop")),
    (EmbeddedIcon::Lock, solid!("lock")),
    (EmbeddedIcon::Restart, solid!("refresh")),
    (EmbeddedIcon::Search, solid!("search")),
    (EmbeddedIcon::Music, solid!("music")),
    (EmbeddedIcon::Previous, solid!("skip-back")),
    (EmbeddedIcon::Play, solid!("play")),
    (EmbeddedIcon::Pause, solid!("pause")),
    (EmbeddedIcon::Next, solid!("skip-forward")),
    (EmbeddedIcon::Open, solid!("external-link")),
    (EmbeddedIcon::Pin, solid!("pin")),
    (EmbeddedIcon::PinOff, solid!("pin-off")),
    (EmbeddedIcon::Image, solid!("image")),
    (EmbeddedIcon::SignOut, solid!("log-out")),
    (EmbeddedIcon::Folder, solid!("folder")),
    (EmbeddedIcon::ChevronLeft, solid!("chevron-left")),
    (EmbeddedIcon::ChevronRight, solid!("chevron-right")),
    (EmbeddedIcon::File, solid!("file")),
];

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) struct RasterSize {
    width: NonZeroU32,
    height: NonZeroU32,
}

impl RasterSize {
    pub(super) const fn new(width: u32, height: u32) -> Option<Self> {
        let Some(width) = NonZeroU32::new(width) else {
            return None;
        };
        let Some(height) = NonZeroU32::new(height) else {
            return None;
        };
        Some(Self { width, height })
    }

    pub(super) const fn width(self) -> u32 {
        self.width.get()
    }

    pub(super) const fn height(self) -> u32 {
        self.height.get()
    }
}

pub(super) struct RasterImage {
    size: RasterSize,
    pixels: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) struct IconTint {
    red: u8,
    green: u8,
    blue: u8,
}

impl IconTint {
    pub(super) fn from_color(color: Color) -> Self {
        Self {
            red: color_component(color.red),
            green: color_component(color.green),
            blue: color_component(color.blue),
        }
    }
}

impl RasterImage {
    pub(super) const fn size(&self) -> RasterSize {
        self.size
    }

    pub(super) fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub(super) fn stride(&self) -> Result<u32, AssetError> {
        self.size
            .width()
            .checked_mul(4)
            .ok_or(AssetError::RasterTooLarge)
    }
}

pub(super) struct EmbeddedIconCache {
    trees: HashMap<EmbeddedIcon, usvg::Tree>,
    rasters:
        BoundedResourceCache<(EmbeddedIcon, RasterSize, Option<IconTint>), RasterImage>,
    transient_raster: Option<RasterImage>,
}

impl EmbeddedIconCache {
    pub(super) fn create() -> Result<Self, AssetError> {
        let mut trees = HashMap::new();
        for &(asset, source) in EMBEDDED_ICONS {
            trees.insert(
                asset,
                usvg::Tree::from_data(source, &usvg::Options::default())?,
            );
        }
        Ok(Self {
            trees,
            rasters: BoundedResourceCache::new(
                CacheClass::SvgRasters,
                SVG_RASTER_CACHE_BYTES,
            ),
            transient_raster: None,
        })
    }

    pub(super) fn rasterize(
        &mut self,
        asset: EmbeddedIcon,
        size: RasterSize,
        tint: IconTint,
    ) -> Result<&RasterImage, AssetError> {
        let tint = (asset != EmbeddedIcon::LotusPixel).then_some(tint);
        let key = (asset, size, tint);
        if let Some(raster) = self.rasters.get(&key) {
            self.transient_raster = None;
            return Ok(raster);
        }

        let tree = self.trees.get(&asset).ok_or(AssetError::CacheInvariant)?;
        let mut raster = rasterize_tree(tree, size)?;
        if let Some(tint) = tint {
            tint_interface_symbol(&mut raster.pixels, tint);
        }

        let raster_bytes = raster.pixels().len();
        if let Some(raster) = self.rasters.insert(key, raster, raster_bytes) {
            self.transient_raster = Some(raster);
            return self
                .transient_raster
                .as_ref()
                .ok_or(AssetError::CacheInvariant);
        }

        self.transient_raster = None;
        self.rasters.get(&key).ok_or(AssetError::CacheInvariant)
    }
}

#[derive(Debug, Error)]
pub enum AssetError {
    #[error("embedded SVG could not be parsed: {0}")]
    InvalidSvg(#[from] usvg::Error),
    #[error("requested SVG raster is too large")]
    RasterTooLarge,
    #[error("SVG raster cache lost an inserted entry")]
    CacheInvariant,
}

fn rasterize_tree(tree: &usvg::Tree, size: RasterSize) -> Result<RasterImage, AssetError> {
    if size.width() > MAX_RASTER_DIMENSION || size.height() > MAX_RASTER_DIMENSION {
        return Err(AssetError::RasterTooLarge);
    }

    let mut pixmap =
        Pixmap::new(size.width(), size.height()).ok_or(AssetError::RasterTooLarge)?;
    let tree_size = tree.size();
    let transform = Transform::from_scale(
        pixels_to_f32(size.width()) / tree_size.width(),
        pixels_to_f32(size.height()) / tree_size.height(),
    );
    resvg::render(tree, transform, &mut pixmap.as_mut());

    let mut pixels = pixmap.take();
    rgba_to_bgra(&mut pixels);
    Ok(RasterImage { size, pixels })
}

fn rgba_to_bgra(pixels: &mut [u8]) {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
}

fn tint_interface_symbol(pixels: &mut [u8], tint: IconTint) {
    const MAX: u16 = 255;
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        pixel[0] = u8::try_from(alpha * u16::from(tint.blue) / MAX).unwrap_or(u8::MAX);
        pixel[1] = u8::try_from(alpha * u16::from(tint.green) / MAX).unwrap_or(u8::MAX);
        pixel[2] = u8::try_from(alpha * u16::from(tint.red) / MAX).unwrap_or(u8::MAX);
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "normalized theme components are clamped to the byte range"
)]
fn color_component(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * f32::from(u8::MAX)).round() as u8
}

#[allow(
    clippy::cast_precision_loss,
    reason = "asset raster dimensions are capped well below f32's exact integer range"
)]
const fn pixels_to_f32(value: u32) -> f32 {
    value as f32
}
