use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, DynamicImage, Frame, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use lotus_assets::{
    CustomImageError, MascotLoopCount, import_application_icon, import_custom_image,
    load_custom_image, load_mascot_image,
};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        loop {
            let serial = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("lotus-assets-{}-{serial}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("could not create test directory: {error}"),
            }
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn png(path: &Path, width: u32, height: u32, pixel: [u8; 4]) {
    RgbaImage::from_pixel(width, height, Rgba(pixel))
        .save_with_format(path, ImageFormat::Png)
        .unwrap();
}

fn gif(path: &Path, width: u32, frames: usize, repeat: Repeat, red: u8) {
    gif_with_dimensions(path, width, 1, frames, repeat, red);
}

fn gif_with_dimensions(
    path: &Path,
    width: u32,
    height: u32,
    frames: usize,
    repeat: Repeat,
    red: u8,
) {
    let mut bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut bytes);
        encoder.set_repeat(repeat).unwrap();
        for index in 0..frames {
            let image = RgbaImage::from_pixel(
                width,
                height,
                Rgba([red, u8::try_from(index).unwrap_or_default(), 0, 255]),
            );
            let frame = Frame::from_parts(image, 0, 0, Delay::from_numer_denom_ms(1, 1));
            encoder.encode_frame(frame).unwrap();
        }
    }
    fs::write(path, bytes).unwrap();
}

fn oriented_jpeg(jpeg: &[u8]) -> Vec<u8> {
    // EXIF little-endian TIFF, one SHORT orientation tag with value 6 (90 degrees).
    let exif = [
        b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3,
        0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
    ];
    let mut bytes = jpeg[..2].to_vec();
    bytes.extend_from_slice(&[0xFF, 0xE1, 0, 34]);
    bytes.extend_from_slice(&exif);
    bytes.extend_from_slice(&jpeg[2..]);
    bytes
}

#[test]
fn static_images_convert_to_premultiplied_bgra() {
    let directory = TestDirectory::new();
    let path = directory.file("image.png");
    png(&path, 1, 1, [200, 100, 50, 128]);
    let image = load_custom_image(&path).unwrap();
    assert_eq!((image.width(), image.height()), (1, 1));
    assert_eq!(image.pixels(), [25, 50, 100, 128]);
    png(&path, 1, 1, [255, 128, 64, 0]);
    assert_eq!(load_custom_image(&path).unwrap().pixels(), [0, 0, 0, 0]);
}

#[test]
fn image_content_is_detected_independently_of_the_extension() {
    let directory = TestDirectory::new();
    let path = directory.file("image.dat");
    png(&path, 1, 1, [255, 0, 0, 255]);
    let image = load_custom_image(&path).unwrap();
    assert_eq!((image.width(), image.height()), (1, 1));
    assert_eq!(image.pixels(), [0, 0, 255, 255]);
}

#[test]
fn large_static_images_thumbnail_with_their_aspect_ratio() {
    let directory = TestDirectory::new();
    let path = directory.file("image.png");
    png(&path, 1_536, 768, [1, 2, 3, 255]);
    let image = load_custom_image(&path).unwrap();
    assert_eq!((image.width(), image.height()), (512, 256));
}

#[test]
fn raster_identity_includes_geometry_as_well_as_pixels() {
    let directory = TestDirectory::new();
    let path = directory.file("image.png");
    png(&path, 1, 2, [1, 2, 3, 255]);
    let first = load_custom_image(&path).unwrap();
    png(&path, 2, 1, [1, 2, 3, 255]);
    let second = load_custom_image(&path).unwrap();
    assert_ne!(first.id(), second.id());
}

#[test]
fn gif_repetitions_include_the_initial_playthrough() {
    let directory = TestDirectory::new();
    let path = directory.file("image.gif");
    for (repeat, expected) in [
        (Repeat::Finite(0), MascotLoopCount::Finite(1)),
        (Repeat::Finite(1), MascotLoopCount::Finite(2)),
        (Repeat::Infinite, MascotLoopCount::Infinite),
    ] {
        gif(&path, 1, 2, repeat, 255);
        let animation = load_mascot_image(&path).unwrap().animation.unwrap();
        assert_eq!(animation.loop_count, expected);
        assert_eq!(animation.frames.len(), 2);
        assert_eq!(animation.frames[0].delay, Duration::from_millis(20));
    }
}

#[test]
fn changed_gif_content_at_the_same_path_has_new_frame_identity() {
    let directory = TestDirectory::new();
    let path = directory.file("image.gif");
    gif(&path, 1, 2, Repeat::Infinite, 255);
    let first = load_mascot_image(&path).unwrap();
    gif(&path, 1, 2, Repeat::Infinite, 0);
    let second = load_mascot_image(&path).unwrap();
    assert_ne!(first.icon.id(), second.icon.id());
}

#[test]
fn excessive_animation_frames_are_rejected() {
    let directory = TestDirectory::new();
    let path = directory.file("image.gif");
    gif(&path, 1, 121, Repeat::Infinite, 255);
    assert!(matches!(
        load_mascot_image(&path),
        Err(CustomImageError::AnimatedMascotTooLarge)
    ));
}

#[test]
fn oversized_animation_dimensions_are_rejected() {
    let directory = TestDirectory::new();
    let path = directory.file("image.gif");
    gif(&path, 513, 2, Repeat::Infinite, 255);
    assert!(matches!(
        load_mascot_image(&path),
        Err(CustomImageError::AnimatedMascotTooLarge)
    ));
}

#[test]
fn retained_animation_pixels_are_bounded_across_frames() {
    let directory = TestDirectory::new();
    let path = directory.file("image.gif");
    gif_with_dimensions(&path, 512, 512, 17, Repeat::Infinite, 255);
    assert!(matches!(
        load_mascot_image(&path),
        Err(CustomImageError::AnimatedMascotTooLarge)
    ));
}

#[test]
fn decoded_pixel_budget_is_checked_before_reading_a_large_raster() {
    let directory = TestDirectory::new();
    let path = directory.file("image.bmp");
    // Valid BMP metadata for an 8192-square RGBA raster; no pixel allocation is
    // needed to prove that its 256 MiB output exceeds the decoding budget.
    let mut header = vec![0_u8; 54];
    header[..2].copy_from_slice(b"BM");
    header[2..6].copy_from_slice(&(54_u32 + 8192 * 8192 * 4).to_le_bytes());
    header[10..14].copy_from_slice(&54_u32.to_le_bytes());
    header[14..18].copy_from_slice(&40_u32.to_le_bytes());
    header[18..22].copy_from_slice(&8192_i32.to_le_bytes());
    header[22..26].copy_from_slice(&8192_i32.to_le_bytes());
    header[26..28].copy_from_slice(&1_u16.to_le_bytes());
    header[28..30].copy_from_slice(&32_u16.to_le_bytes());
    fs::write(&path, header).unwrap();
    assert!(matches!(
        load_custom_image(&path),
        Err(CustomImageError::ImageTooLarge)
    ));
}

#[test]
fn oversized_encoded_files_are_rejected_before_decoding() {
    let directory = TestDirectory::new();
    let path = directory.file("image.png");
    fs::File::create(&path)
        .unwrap()
        .set_len(16 * 1024 * 1024 + 1)
        .unwrap();
    assert!(matches!(
        load_custom_image(&path),
        Err(CustomImageError::ImageTooLarge)
    ));
}

#[test]
fn static_source_dimensions_are_bounded() {
    let directory = TestDirectory::new();
    let path = directory.file("image.png");
    png(&path, 8_193, 1, [1, 2, 3, 255]);
    assert!(matches!(
        load_custom_image(&path),
        Err(CustomImageError::Image(image::ImageError::Limits(_)))
    ));
}

#[test]
fn repeated_import_repairs_a_damaged_content_addressed_asset() {
    let directory = TestDirectory::new();
    let source = directory.file("image.png");
    png(&source, 2, 2, [255, 0, 0, 255]);
    let imported = import_custom_image(&source, &directory.0).unwrap();
    fs::write(&imported, b"damaged").unwrap();
    assert_eq!(
        import_custom_image(&source, &directory.0).unwrap(),
        imported
    );
    assert_eq!(
        &load_custom_image(&imported).unwrap().pixels()[..4],
        [0, 0, 255, 255]
    );
}

#[test]
fn imported_icons_are_square_and_centered_on_transparent_pixels() {
    let directory = TestDirectory::new();
    let source = directory.file("image.png");
    png(&source, 4, 2, [255, 0, 0, 255]);
    let imported = import_application_icon(&source, &directory.0).unwrap();
    let icon = load_custom_image(&imported).unwrap();
    assert_eq!((icon.width(), icon.height()), (4, 4));
    assert_eq!(&icon.pixels()[..16], [0; 16]);
    assert_eq!(&icon.pixels()[16..20], [0, 0, 255, 255]);
}

#[test]
fn gif_import_stores_the_validated_source_bytes() {
    let directory = TestDirectory::new();
    let source = directory.file("image.gif");
    gif(&source, 1, 2, Repeat::Finite(1), 255);
    let imported = import_custom_image(&source, &directory.0).unwrap();
    assert_eq!(fs::read(&imported).unwrap(), fs::read(&source).unwrap());
    assert_eq!(
        load_mascot_image(&imported)
            .unwrap()
            .animation
            .unwrap()
            .loop_count,
        MascotLoopCount::Finite(2)
    );
}

#[test]
fn jpeg_orientation_is_applied_before_asset_storage() {
    let directory = TestDirectory::new();
    let source = directory.file("image.jpg");
    let mut encoded = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(RgbImage::from_pixel(2, 3, Rgb([255, 0, 0])))
        .write_to(&mut encoded, ImageFormat::Jpeg)
        .unwrap();
    let jpeg = encoded.into_inner();
    fs::write(&source, oriented_jpeg(&jpeg)).unwrap();
    let imported = import_custom_image(&source, &directory.0).unwrap();
    let image = load_custom_image(&imported).unwrap();
    assert_eq!((image.width(), image.height()), (3, 2));
}

#[test]
fn high_resolution_jpeg_imports_scale_during_decode_and_preserve_orientation() {
    let directory = TestDirectory::new();
    let source = directory.file("photo.jpg");
    let mut encoded = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(RgbImage::from_pixel(6_000, 4_000, Rgb([220, 40, 20])))
        .write_to(&mut encoded, ImageFormat::Jpeg)
        .unwrap();
    let jpeg = encoded.into_inner();
    fs::write(&source, &jpeg).unwrap();
    let image = load_custom_image(&source).unwrap();
    assert_eq!((image.width(), image.height()), (512, 341));
    for (actual, expected) in image.pixels()[..4].iter().zip([20_u8, 40, 220, 255]) {
        assert!(actual.abs_diff(expected) <= 2);
    }
    fs::write(&source, oriented_jpeg(&jpeg)).unwrap();
    let imported = import_custom_image(&source, &directory.0).unwrap();
    let image = load_custom_image(&imported).unwrap();
    assert_eq!((image.width(), image.height()), (341, 512));
}
