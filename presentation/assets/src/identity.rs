use std::fmt::Write as _;

use image::RgbaImage;
use sha2::{Digest, Sha256};

pub(crate) fn image_identity(image: &RgbaImage) -> String {
    let mut digest = Sha256::new();
    digest.update(image.width().to_le_bytes());
    digest.update(image.height().to_le_bytes());
    digest.update(image.as_raw());
    hex_identity(&digest.finalize())
}

pub(crate) fn bytes_identity(bytes: &[u8]) -> String {
    hex_identity(&Sha256::digest(bytes))
}

fn hex_identity(bytes: &[u8]) -> String {
    let mut identity = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(identity, "{byte:02x}").expect("writing to a String cannot fail");
    }
    identity
}
