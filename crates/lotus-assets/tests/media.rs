use std::io::Cursor;

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use lotus_assets::{CustomImageError, decode_media_artwork};

fn png(image: RgbaImage) -> Vec<u8> {
    let mut encoded = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut encoded, ImageFormat::Png)
        .unwrap();
    encoded.into_inner()
}

#[test]
fn artwork_is_center_cropped_instead_of_stretched() {
    let encoded = png(RgbaImage::from_fn(480, 160, |x, _| {
        Rgba(match x {
            0..160 => [255, 0, 0, 255],
            160..320 => [0, 255, 0, 255],
            _ => [0, 0, 255, 255],
        })
    }));
    let artwork = decode_media_artwork("player", &encoded).unwrap();
    assert_eq!((artwork.width(), artwork.height()), (160, 160));
    assert!(
        artwork
            .pixels()
            .chunks_exact(4)
            .all(|pixel| pixel == [0, 255, 0, 255])
    );
}

#[test]
fn artwork_uses_premultiplied_bgra_and_can_fill_from_a_small_source() {
    let encoded = png(RgbaImage::from_pixel(2, 4, Rgba([255, 127, 63, 128])));
    let artwork = decode_media_artwork("player", &encoded).unwrap();
    assert_eq!((artwork.width(), artwork.height()), (160, 160));
    assert_eq!(&artwork.pixels()[..4], &[31, 63, 128, 128]);
}

#[test]
fn oversized_encoded_artwork_is_rejected_before_format_detection() {
    assert!(matches!(
        decode_media_artwork("player", &vec![0; 8 * 1024 * 1024 + 1]),
        Err(CustomImageError::ImageTooLarge)
    ));
}

#[test]
fn extreme_aspect_ratios_crop_before_enlarging() {
    let encoded = png(RgbaImage::from_fn(8192, 1, |x, _| {
        if x == 4095 {
            Rgba([0, 255, 0, 255])
        } else {
            Rgba([255, 0, 0, 255])
        }
    }));
    let artwork = decode_media_artwork("player", &encoded).unwrap();
    assert!(
        artwork
            .pixels()
            .chunks_exact(4)
            .all(|pixel| pixel == [0, 255, 0, 255])
    );
}

#[test]
fn oversized_decoded_artwork_is_rejected_before_pixel_allocation() {
    let mut header = vec![0; 54];
    header[..2].copy_from_slice(b"BM");
    header[2..6].copy_from_slice(&(54_u32 + 8192 * 8192 * 4).to_le_bytes());
    header[10..14].copy_from_slice(&54_u32.to_le_bytes());
    header[14..18].copy_from_slice(&40_u32.to_le_bytes());
    header[18..22].copy_from_slice(&8192_i32.to_le_bytes());
    header[22..26].copy_from_slice(&8192_i32.to_le_bytes());
    header[26..28].copy_from_slice(&1_u16.to_le_bytes());
    header[28..30].copy_from_slice(&32_u16.to_le_bytes());
    assert!(matches!(
        decode_media_artwork("player", &header),
        Err(CustomImageError::ImageTooLarge)
    ));
}

#[test]
fn artwork_dimensions_share_static_asset_limits() {
    let encoded = png(RgbaImage::from_pixel(8193, 1, Rgba([1, 2, 3, 255])));
    assert!(matches!(
        decode_media_artwork("player", &encoded),
        Err(CustomImageError::Image(image::ImageError::Limits(_)))
    ));
}

#[test]
fn artwork_identity_tracks_source_and_decoded_content() {
    let red = png(RgbaImage::from_pixel(1, 1, Rgba([255, 0, 0, 255])));
    let blue = png(RgbaImage::from_pixel(1, 1, Rgba([0, 0, 255, 255])));
    let first = decode_media_artwork("player", &red).unwrap();
    assert_eq!(first, decode_media_artwork("player", &red).unwrap());
    assert_ne!(
        first.id(),
        decode_media_artwork("player", &blue).unwrap().id()
    );
    assert_ne!(
        first.id(),
        decode_media_artwork("other player", &red).unwrap().id()
    );
    assert!(decode_media_artwork("player", b"invalid artwork").is_err());
}
