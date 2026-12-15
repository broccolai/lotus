//! Check a self-hosted stable feed and stage its verified Windows installer.

use std::io;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::time::Duration;

use thiserror::Error;

use crate::client::{Client, MetadataError, Redirects, RequestError};
use crate::feed::{ManifestError, StableManifest};
use crate::{StageError, StageLayout, UpdateStatus, Version, compare};

pub struct Feed<'a> {
    base: &'a str,
    product: &'a str,
    maximum: NonZeroU64,
    client: Client,
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("The update service is not configured")]
    Configuration,
    #[error(transparent)]
    Metadata(#[from] MetadataError),
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    #[error("Update service: {0}")]
    Request(#[from] RequestError),
    #[error(transparent)]
    Stage(#[from] StageError),
}

impl<'a> Feed<'a> {
    /// Use the app's configured HTTPS base URL and trusted installer prefix.
    /// The stable feed serves its assets directly, without redirects.
    ///
    /// # Errors
    /// Rejects a base without an HTTPS prefix or with a trailing slash.
    pub fn new(
        base: &'a str,
        product: &'a str,
        maximum: NonZeroU64,
        user_agent: &str,
        timeout: Duration,
    ) -> Result<Self, Error> {
        let base = base.trim();
        if !base.starts_with("https://") || base.ends_with('/') {
            return Err(Error::Configuration);
        }
        Ok(Self {
            base,
            product,
            maximum,
            client: Client::new(user_agent, timeout, Redirects::Reject),
        })
    }

    /// Return a validated offer when the feed has a newer stable release.
    ///
    /// # Errors
    /// Returns an error when the service fails or its metadata is invalid.
    pub fn check(&self, current: &Version) -> Result<Option<StableManifest>, Error> {
        let release = self.client.stable_manifest(self.base)?;
        let latest = release.validate(self.product, self.maximum)?;
        Ok(
            (compare(current, &latest.version) == UpdateStatus::Available)
                .then_some(release),
        )
    }

    /// Download the offered installer and commit a stage only after verifying its bytes.
    /// The app supplies its staging layout and ownership marker encoding.
    ///
    /// # Errors
    /// Returns an error on invalid metadata, a failed request, or a failed stage.
    pub fn stage(
        &self,
        release: &StableManifest,
        layout: &StageLayout<'_>,
        marker: impl FnOnce(&Path) -> io::Result<Vec<u8>>,
    ) -> Result<PathBuf, Error> {
        let verified = release.validate(self.product, self.maximum)?;
        let installer =
            self.client
                .stable_installer(self.base, self.product, &verified.version)?;
        Ok(layout.stage(verified.artifact, installer, self.maximum, marker)?)
    }
}
