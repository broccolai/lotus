//! Parse supported release feeds from a response body supplied by the host.

mod github;
mod manifest;

use std::io::{self, Read};

use lotus_framework_storage::read_bounded;
use serde::de::DeserializeOwned;
use thiserror::Error;

pub use self::github::{GitHubRelease, MissingAsset, WindowsAssets};
pub use self::manifest::{ManifestError, StableManifest, ValidatedManifest};
use crate::Version;

#[derive(Debug, Error)]
pub enum FeedError {
    #[error("could not read update metadata: {0}")]
    Read(#[from] io::Error),
    #[error("invalid update metadata: {0}")]
    Json(#[from] serde_json::Error),
}

/// Use the app's fixed product prefix and a parsed release version.
pub fn windows_x64_installer(product: &str, version: &Version) -> String {
    format!("{product}-v{version}-windows-x86_64-setup.exe")
}

pub(crate) fn read_json<T: DeserializeOwned>(
    reader: impl Read,
    limit: u64,
) -> Result<T, FeedError> {
    let bytes = read_bounded(reader, limit)?;
    Ok(serde_json::from_slice(&bytes)?)
}
