use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use atomic_write_file::AtomicWriteFile;
use image::{DynamicImage, ImageFormat, RgbaImage, imageops};

use crate::decode::ImageSource;
use crate::identity::{bytes_identity, image_identity};
use crate::{CustomImageError, MAX_DIMENSION};

pub fn import_custom_image(
    source: &Path,
    settings_directory: &Path,
) -> Result<PathBuf, CustomImageError> {
    let source_image = ImageSource::read(source)?;
    let (name, bytes) = if source_image.format == ImageFormat::Gif {
        // Validate exactly the bytes being stored, rather than reopening a path
        // which another process can change between validation and import.
        let _ = source_image.decode_animation(source)?;
        (
            format!("mascot-{}.gif", bytes_identity(&source_image.bytes)),
            source_image.bytes,
        )
    } else {
        let image = source_image.decode_static()?;
        (
            format!("mascot-{}.png", image_identity(&image)),
            encode_png(image)?,
        )
    };
    store(settings_directory.join("assets").join(name), &bytes)
}

pub fn import_application_icon(
    source: &Path,
    settings_directory: &Path,
) -> Result<PathBuf, CustomImageError> {
    let image = square_image(&ImageSource::read(source)?.decode_static()?);
    let identity = image_identity(&image);
    let bytes = encode_png(image)?;
    store(
        settings_directory
            .join("assets")
            .join("app-icons")
            .join(format!("{identity}.png")),
        &bytes,
    )
}

fn store(destination: PathBuf, bytes: &[u8]) -> Result<PathBuf, CustomImageError> {
    let directory = destination
        .parent()
        .expect("generated assets have a directory");
    fs::create_dir_all(directory).map_err(|source| CustomImageError::Store {
        path: directory.to_path_buf(),
        source,
    })?;
    // Content-addressed filenames remain stable across repeated imports. Rewrite
    // atomically so a preexisting damaged asset can recover from the original.
    let mut output =
        AtomicWriteFile::open(&destination).map_err(|source| CustomImageError::Store {
            path: destination.clone(),
            source,
        })?;
    output
        .write_all(bytes)
        .map_err(|source| CustomImageError::Store {
            path: destination.clone(),
            source,
        })?;
    output.commit().map_err(|source| CustomImageError::Store {
        path: destination.clone(),
        source,
    })?;
    Ok(destination)
}

fn square_image(image: &RgbaImage) -> RgbaImage {
    let side = image.width().max(image.height()).clamp(1, MAX_DIMENSION);
    let mut canvas = RgbaImage::new(side, side);
    let left = side.saturating_sub(image.width()) / 2;
    let top = side.saturating_sub(image.height()) / 2;
    imageops::overlay(&mut canvas, image, i64::from(left), i64::from(top));
    canvas
}

fn encode_png(image: RgbaImage) -> Result<Vec<u8>, CustomImageError> {
    let mut encoded = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image).write_to(&mut encoded, ImageFormat::Png)?;
    Ok(encoded.into_inner())
}
