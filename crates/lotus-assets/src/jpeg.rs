use image::{DynamicImage, GrayImage, RgbImage};
use jpeg_decoder::{CodingProcess, Decoder, ImageInfo, PixelFormat};

use crate::decode::MAX_ENCODED_BYTES;
use crate::{CustomImageError, MAX_DIMENSION};

const MAX_WORKING_BYTES: u64 = 384 * 1024 * 1024;
// Encoded data, copied metadata, worker stacks, current MCU rows and scaled
// rasters. Full coefficient storage and queued rows are budgeted separately.
const WORKING_OVERHEAD_BYTES: u64 = 3 * MAX_ENCODED_BYTES + 32 * 1024 * 1024;

pub(crate) fn decode_thumbnail(encoded: &[u8]) -> Result<DynamicImage, CustomImageError> {
    let mut decoder = Decoder::new(encoded);
    decoder.read_info()?;
    let info = decoder.info().ok_or_else(invalid_pixels)?;
    if !within_working_budget(info) {
        return Err(CustomImageError::ImageTooLarge);
    }
    let requested = u16::try_from(MAX_DIMENSION).expect("thumbnail size fits u16");
    let (width, height) = decoder.scale(requested, requested)?;
    decoder.set_max_decoding_buffer_size(8 * 1024 * 1024);
    let pixels = decoder.decode()?;
    drop(decoder);
    if pixels.len()
        != usize::from(width) * usize::from(height) * info.pixel_format.pixel_bytes()
    {
        return Err(invalid_pixels());
    }
    let (width, height) = (u32::from(width), u32::from(height));
    let image = match info.pixel_format {
        PixelFormat::L8 => {
            GrayImage::from_raw(width, height, pixels).map(DynamicImage::ImageLuma8)
        }
        PixelFormat::RGB24 => {
            RgbImage::from_raw(width, height, pixels).map(DynamicImage::ImageRgb8)
        }
        PixelFormat::CMYK32 => {
            let rgb = pixels
                .chunks_exact(4)
                .flat_map(|pixel| {
                    let black = u16::from(255 - pixel[3]);
                    [pixel[0], pixel[1], pixel[2]].map(|channel| {
                        u8::try_from(u16::from(255 - channel) * black / 255)
                            .unwrap_or(u8::MAX)
                    })
                })
                .collect();
            RgbImage::from_raw(width, height, rgb).map(DynamicImage::ImageRgb8)
        }
        PixelFormat::L16 => None,
    };
    image.ok_or_else(invalid_pixels)
}

fn within_working_budget(info: ImageInfo) -> bool {
    let copies = match info.coding_process {
        CodingProcess::DctSequential => 1,
        CodingProcess::DctProgressive => 2,
        // Lossless JPEG does not honor the DCT scale used by this path.
        CodingProcess::Lossless => return false,
    };
    // Sampling factors are at most four: padding to a 32-pixel MCU bounds
    // every component without assuming that a camera used chroma subsampling.
    let width = u64::from(info.width).next_multiple_of(32);
    let height = u64::from(info.height).next_multiple_of(32);
    let components = info.pixel_format.pixel_bytes() as u64;
    let coefficients = width * height * components * 2;
    // Even sequential decoding can queue a full frame of coefficient rows if
    // workers are descheduled. Progressive decoding also retains the full frame.
    coefficients * copies + WORKING_OVERHEAD_BYTES <= MAX_WORKING_BYTES
}

fn invalid_pixels() -> CustomImageError {
    jpeg_decoder::Error::Format("invalid scaled JPEG pixel data".into()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(width: u16, height: u16, coding_process: CodingProcess) -> ImageInfo {
        ImageInfo {
            width,
            height,
            pixel_format: PixelFormat::RGB24,
            coding_process,
        }
    }

    #[test]
    fn common_photos_fit_even_without_chroma_subsampling() {
        assert!(within_working_budget(info(
            8_064,
            6_048,
            CodingProcess::DctSequential
        )));
        assert!(within_working_budget(info(
            6_000,
            4_000,
            CodingProcess::DctProgressive
        )));
    }

    #[test]
    fn small_output_does_not_exempt_full_progressive_coefficient_storage() {
        assert!(!within_working_budget(info(
            8_064,
            6_048,
            CodingProcess::DctProgressive
        )));
        assert!(!within_working_budget(info(
            8_192,
            8_192,
            CodingProcess::DctSequential
        )));
        assert!(!within_working_budget(info(
            6_000,
            4_000,
            CodingProcess::Lossless
        )));
    }
}
