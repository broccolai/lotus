use std::io::Read;

use serde::Deserialize;
use thiserror::Error;

use super::{FeedError, read_json, windows_x64_installer};
use crate::{Channel, Publication, Release, Version, latest, parse_tag};

const RELEASES_LIMIT: u64 = 10 * 1024 * 1024;

pub struct GitHubRelease {
    pub version: Version,
    pub page_url: String,
    pub notes: Option<String>,
    assets: Vec<Asset>,
}

pub struct WindowsAssets<'a> {
    pub installer: &'a str,
    pub installer_size: Option<std::num::NonZeroU64>,
    pub checksum: &'a str,
}

#[derive(Debug, Error)]
#[error("the selected release is missing its {name} asset")]
pub struct MissingAsset {
    pub name: String,
}

impl GitHubRelease {
    /// Read a releases API response and select the newest eligible release.
    ///
    /// # Errors
    /// Returns an error on I/O, an oversized response, or invalid JSON.
    pub fn latest(reader: impl Read, channel: Channel) -> Result<Option<Self>, FeedError> {
        let releases: Vec<WireRelease> = read_json(reader, RELEASES_LIMIT)?;
        let candidates = releases.into_iter().filter_map(|release| {
            let version = parse_tag(&release.tag_name).ok()?;
            let publication = if release.draft {
                Publication::Draft
            } else if release.prerelease {
                Publication::Prerelease
            } else {
                Publication::Stable
            };
            Some(Release {
                version,
                publication,
                metadata: release,
            })
        });
        Ok(latest(candidates, channel).map(|release| Self {
            version: release.version,
            page_url: release.metadata.html_url,
            notes: release.metadata.body,
            assets: release.metadata.assets,
        }))
    }

    /// Look up a published asset by the exact filename expected by the host.
    pub fn asset(&self, name: &str) -> Option<&str> {
        self.assets
            .iter()
            .find(|asset| asset.name == name)
            .map(|asset| asset.browser_download_url.as_str())
    }

    /// Resolve the product's Windows x64 installer and its SHA-256 sidecar by name.
    ///
    /// # Errors
    /// Returns the first missing asset, if either file is absent.
    pub fn windows_assets(&self, product: &str) -> Result<WindowsAssets<'_>, MissingAsset> {
        let installer_name = windows_x64_installer(product, &self.version);
        let checksum_name = format!("{installer_name}.sha256");
        Ok(WindowsAssets {
            installer_size: self
                .assets
                .iter()
                .find(|asset| asset.name == installer_name)
                .and_then(|asset| asset.size)
                .and_then(std::num::NonZeroU64::new),
            installer: self.asset(&installer_name).ok_or(MissingAsset {
                name: installer_name,
            })?,
            checksum: self.asset(&checksum_name).ok_or(MissingAsset {
                name: checksum_name,
            })?,
        })
    }
}

#[derive(Deserialize)]
struct WireRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    html_url: String,
    assets: Vec<Asset>,
    #[serde(default)]
    body: Option<String>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: Option<u64>,
}
