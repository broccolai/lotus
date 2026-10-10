use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;
use std::time::Duration;

use image::codecs::gif::GifDecoder;
use image::{
    AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits,
    RgbaImage,
};
use lotus_ui::icon::RasterIcon;

use crate::identity::{bytes_identity, image_identity};
use crate::{
    CustomImageError, MAX_DIMENSION, MascotAnimation, MascotFrame, MascotImage,
    MascotLoopCount,
};

pub(super) const MAX_ENCODED_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SOURCE_DIMENSION: u32 = 8_192;
const MAX_STATIC_DECODED_BYTES: u64 = 64 * 1024 * 1024;
const MAX_MASCOT_FRAMES: usize = 120;
const MAX_MASCOT_DECODED_BYTES: u64 = 16 * 1024 * 1024;
const MIN_FRAME_DELAY: Duration = Duration::from_millis(20);
const MAX_FRAME_DELAY: Duration = Duration::from_secs(60);

pub(crate) struct ImageSource {
    pub(crate) bytes: Vec<u8>,
    pub(crate) format: ImageFormat,
}

impl ImageSource {
    pub(crate) fn read(path: &Path) -> Result<Self, CustomImageError> {
        let file = File::open(path).map_err(image::ImageError::IoError)?;
        let length = file.metadata().map_err(image::ImageError::IoError)?.len();
        if length > MAX_ENCODED_BYTES {
            return Err(CustomImageError::ImageTooLarge);
        }
        let mut bytes = Vec::with_capacity(usize::try_from(length).unwrap_or_default());
        file.take(MAX_ENCODED_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(image::ImageError::IoError)?;
        if bytes.len() as u64 > MAX_ENCODED_BYTES {
            return Err(CustomImageError::ImageTooLarge);
        }
        let format = image::guess_format(&bytes)?;
        Ok(Self { bytes, format })
    }

    pub(crate) fn decode_static(&self) -> Result<RgbaImage, CustomImageError> {
        let mut image = decode_static_image(&self.bytes, self.format)?;
        if image.width() > MAX_DIMENSION || image.height() > MAX_DIMENSION {
            image = image.thumbnail(MAX_DIMENSION, MAX_DIMENSION);
        }
        Ok(image.to_rgba8())
    }

    pub(crate) fn decode_animation(
        &self,
        path: &Path,
    ) -> Result<MascotImage, CustomImageError> {
        let mut decoder = GifDecoder::new(Cursor::new(&self.bytes))?;
        let (width, height) = decoder.dimensions();
        if width > MAX_DIMENSION || height > MAX_DIMENSION {
            return Err(CustomImageError::AnimatedMascotTooLarge);
        }
        let mut limits = Limits::default();
        limits.max_image_width = Some(MAX_DIMENSION);
        limits.max_image_height = Some(MAX_DIMENSION);
        limits.max_alloc = Some(MAX_MASCOT_DECODED_BYTES);
        decoder.set_limits(limits)?;
        let metadata = gif::DecodeOptions::new().read_info(Cursor::new(&self.bytes))?;
        let loop_count = match metadata.repeat() {
            gif::Repeat::Infinite => MascotLoopCount::Infinite,
            gif::Repeat::Finite(repeats) => MascotLoopCount::Finite(u32::from(repeats) + 1),
        };
        let identity = bytes_identity(&self.bytes);
        let mut frames = Vec::new();
        let mut total_bytes = 0_u64;
        for frame in decoder.into_frames() {
            if frames.len() == MAX_MASCOT_FRAMES {
                return Err(CustomImageError::AnimatedMascotTooLarge);
            }
            let frame = frame?;
            let delay =
                Duration::from(frame.delay()).clamp(MIN_FRAME_DELAY, MAX_FRAME_DELAY);
            let image = frame.into_buffer();
            total_bytes = total_bytes.saturating_add(image.as_raw().len() as u64);
            if total_bytes > MAX_MASCOT_DECODED_BYTES {
                return Err(CustomImageError::AnimatedMascotTooLarge);
            }
            let icon = raster(
                format!("{}#{identity}:{}", path.to_string_lossy(), frames.len()),
                image,
            )?;
            frames.push(MascotFrame { icon, delay });
        }
        let icon = frames
            .first()
            .map(|frame| frame.icon.clone())
            .ok_or(CustomImageError::AnimatedMascotTooLarge)?;
        let animation =
            (frames.len() > 1).then_some(MascotAnimation { frames, loop_count });
        Ok(MascotImage { icon, animation })
    }
}

pub(crate) fn decode_static_image(
    encoded: &[u8],
    format: ImageFormat,
) -> Result<DynamicImage, CustomImageError> {
    let mut reader = ImageReader::with_format(Cursor::new(encoded), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_DIMENSION);
    limits.max_image_height = Some(MAX_SOURCE_DIMENSION);
    limits.max_alloc = Some(MAX_STATIC_DECODED_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    if decoder.total_bytes() > MAX_STATIC_DECODED_BYTES {
        if format == ImageFormat::Jpeg {
            let orientation = decoder
                .orientation()
                .unwrap_or(image::metadata::Orientation::NoTransforms);
            drop(decoder);
            let mut image = crate::jpeg::decode_thumbnail(encoded)?;
            image.apply_orientation(orientation);
            return Ok(image);
        }
        return Err(CustomImageError::ImageTooLarge);
    }
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

pub fn load_mascot_image(path: &Path) -> Result<MascotImage, CustomImageError> {
    let source = ImageSource::read(path)?;
    if source.format == ImageFormat::Gif {
        source.decode_animation(path)
    } else {
        load_static(&source, path).map(|icon| MascotImage {
            icon,
            animation: None,
        })
    }
}

pub fn load_custom_image(path: &Path) -> Result<RasterIcon, CustomImageError> {
    load_static(&ImageSource::read(path)?, path)
}

fn load_static(source: &ImageSource, path: &Path) -> Result<RasterIcon, CustomImageError> {
    let image = source.decode_static()?;
    raster(
        format!("{}#{}", path.to_string_lossy(), image_identity(&image)),
        image,
    )
}

pub(crate) fn raster(
    identity: String,
    image: RgbaImage,
) -> Result<RasterIcon, CustomImageError> {
    let (width, height) = image.dimensions();
    let mut pixels = image.into_raw();
    for pixel in pixels.chunks_exact_mut(4) {
        let [red, green, blue, alpha] = [pixel[0], pixel[1], pixel[2], pixel[3]];
        pixel[0] =
            u8::try_from(u16::from(blue) * u16::from(alpha) / 255).unwrap_or(u8::MAX);
        pixel[1] =
            u8::try_from(u16::from(green) * u16::from(alpha) / 255).unwrap_or(u8::MAX);
        pixel[2] = u8::try_from(u16::from(red) * u16::from(alpha) / 255).unwrap_or(u8::MAX);
    }
    RasterIcon::new(identity, width, height, pixels).map_err(Into::into)
}
