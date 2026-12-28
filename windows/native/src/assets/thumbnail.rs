use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};
use lotus_ui::icon::RasterIcon;

pub(super) fn fit(icon: RasterIcon, side: u32, identity: &str) -> Option<RasterIcon> {
    if icon.width() <= side && icon.height() <= side {
        return Some(icon);
    }
    let source = RgbaImage::from_raw(icon.width(), icon.height(), icon.pixels().to_vec())?;
    let scaled = downsample(source, side);
    let (width, height) = scaled.dimensions();
    RasterIcon::new(identity.into(), width, height, scaled.into_raw()).ok()
}

pub(super) fn downsample(source: RgbaImage, side: u32) -> RgbaImage {
    // Resample the four premultiplied channels together, then restore their
    // alpha bound after the Lanczos kernel.
    let mut scaled = DynamicImage::ImageRgba8(source)
        .resize(side, side, FilterType::Lanczos3)
        .into_rgba8();
    for [blue, green, red, alpha] in scaled.as_mut().as_chunks_mut::<4>().0 {
        *blue = (*blue).min(*alpha);
        *green = (*green).min(*alpha);
        *red = (*red).min(*alpha);
    }
    scaled
}
