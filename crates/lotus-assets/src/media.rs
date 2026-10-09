use image::imageops::FilterType;
use lotus_ui::icon::RasterIcon;

use crate::CustomImageError;
use crate::decode::{decode_static_image, raster};
use crate::identity::{bytes_identity, image_identity};

const MAX_ARTWORK_BYTES: usize = 8 * 1024 * 1024;
const ARTWORK_SAMPLE_SIZE: u32 = 160;

pub fn decode_media_artwork(
    source_id: &str,
    encoded: &[u8],
) -> Result<RasterIcon, CustomImageError> {
    if encoded.len() > MAX_ARTWORK_BYTES {
        return Err(CustomImageError::ImageTooLarge);
    }
    let decoded = decode_static_image(encoded, image::guess_format(encoded)?)?;
    let side = decoded.width().min(decoded.height());
    // Crop before resizing so an extreme aspect ratio cannot allocate an enormous
    // scaled image merely to discard all but its central square.
    let image = decoded
        .crop_imm(
            (decoded.width() - side) / 2,
            (decoded.height() - side) / 2,
            side,
            side,
        )
        .resize_exact(
            ARTWORK_SAMPLE_SIZE,
            ARTWORK_SAMPLE_SIZE,
            FilterType::Lanczos3,
        )
        .to_rgba8();
    raster(
        format!(
            "media:{}:{}",
            bytes_identity(source_id.as_bytes()),
            image_identity(&image),
        ),
        image,
    )
}
