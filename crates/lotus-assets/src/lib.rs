#![forbid(unsafe_code)]

//! Portable image decoding and content-addressed asset storage.

mod decode;
mod identity;
mod jpeg;
mod media;
mod playback;
mod store;

use std::io;
use std::path::PathBuf;
use std::time::Duration;

pub use decode::{load_custom_image, load_mascot_image};
use lotus_ui::icon::{RasterIcon, RasterIconError};
pub use media::decode_media_artwork;
pub use playback::MascotPlayback;
pub use store::{import_application_icon, import_custom_image};
use thiserror::Error;

pub(crate) const MAX_DIMENSION: u32 = 512;

#[derive(Debug, Error)]
pub enum CustomImageError {
    #[error("could not process the selected image: {0}")]
    Image(#[from] image::ImageError),
    #[error("could not process the animated GIF: {0}")]
    Gif(#[from] gif::DecodingError),
    #[error("could not process the selected JPEG: {0}")]
    Jpeg(#[from] jpeg_decoder::Error),
    #[error("could not store the selected image at `{path}`: {source}")]
    Store {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Raster(#[from] RasterIconError),
    #[error("the selected image exceeds Lotus's supported image limits")]
    ImageTooLarge,
    #[error("the animated mascot exceeds Lotus's supported image limits")]
    AnimatedMascotTooLarge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MascotLoopCount {
    Infinite,
    /// Total playthroughs, including the initial one before any GIF repetitions.
    Finite(u32),
}

#[derive(Clone)]
pub struct MascotFrame {
    pub icon: RasterIcon,
    pub delay: Duration,
}

#[derive(Clone)]
pub struct MascotAnimation {
    pub frames: Vec<MascotFrame>,
    pub loop_count: MascotLoopCount,
}

#[derive(Clone)]
pub struct MascotImage {
    pub icon: RasterIcon,
    pub animation: Option<MascotAnimation>,
}
