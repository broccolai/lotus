use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

pub const APP_QUERY_LIMIT: usize = 96;
pub const APP_THUMBNAIL_SIDE: u32 = 32;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum AppRequest {
    List { query: String, page: u16 },
    ChooseIcon(u64),
    RestoreIcon(u64),
    Focus(u64),
    Revert,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct AppPage {
    pub revision: u64,
    pub page: u16,
    pub has_next: bool,
    pub focused: bool,
    pub rows: Vec<AppRow>,
    pub dirty: bool,
    pub issue: Option<AppIssue>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AppRow {
    pub key: u64,
    pub name: String,
    pub customized: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AppThumbnails {
    pub revision: u64,
    pub items: Vec<AppThumbnail>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AppThumbnail {
    pub key: u64,
    pub width: u32,
    pub height: u32,
    pixels: String,
}

impl AppThumbnail {
    pub fn new(key: u64, width: u32, height: u32, rgba: &[u8]) -> Option<Self> {
        (pixel_len(width, height)? == rgba.len()).then(|| Self {
            key,
            width,
            height,
            pixels: STANDARD.encode(rgba),
        })
    }

    pub fn rgba(&self) -> Option<Vec<u8>> {
        let expected = pixel_len(self.width, self.height)?;
        let rgba = STANDARD.decode(&self.pixels).ok()?;
        (rgba.len() == expected).then_some(rgba)
    }
}

fn pixel_len(width: u32, height: u32) -> Option<usize> {
    if width == 0
        || height == 0
        || width > APP_THUMBNAIL_SIDE
        || height > APP_THUMBNAIL_SIDE
    {
        return None;
    }
    usize::try_from(width * height * 4).ok()
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum AppIssue {
    SelectionExpired,
    PickerUnavailable,
    ImportFailed,
}
