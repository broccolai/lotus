use std::io::Read;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::{FeedError, read_json, windows_x64_installer};
use crate::{Artifact, Channel, Publication, Sha256Digest, Version};

const MANIFEST_LIMIT: u64 = 64 * 1024;
const NOTES_LIMIT: usize = 16 * 1024;

/// Version 1 of the self-hosted stable feed. Fields retain their wire format
/// so the same record can be persisted in an install journal.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StableManifest {
    pub schema: u32,
    pub version: String,
    pub installer: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Error)]
pub enum ManifestError {
    #[error(transparent)]
    Version(#[from] semver::Error),
    #[error("The update metadata is invalid")]
    Invalid,
    #[error("The stable update feed contains a prerelease")]
    Prerelease,
}

#[derive(Debug)]
pub struct ValidatedManifest {
    pub version: Version,
    pub artifact: Artifact,
}

impl StableManifest {
    /// Read the wire record within the manifest size limit.
    ///
    /// # Errors
    /// Returns an error on I/O, an oversized response, or invalid JSON.
    pub fn read(reader: impl Read) -> Result<Self, FeedError> {
        read_json(reader, MANIFEST_LIMIT)
    }

    /// Check a feed or journal record for the app's Windows x64 installer.
    /// Supply the trusted product prefix and use the same limit when staging.
    ///
    /// # Errors
    /// Rejects invalid versions, prereleases, and mismatched installer metadata.
    pub fn validate(
        &self,
        product: &str,
        maximum: NonZeroU64,
    ) -> Result<ValidatedManifest, ManifestError> {
        let version = Version::parse(&self.version)?;
        if self.schema != 1
            || self.version != version.to_string()
            || !version.build.is_empty()
            || self.installer != windows_x64_installer(product, &version)
            || self.size > maximum.get()
            || self.notes.len() > NOTES_LIMIT
        {
            return Err(ManifestError::Invalid);
        }
        let size = NonZeroU64::new(self.size).ok_or(ManifestError::Invalid)?;
        let digest = self
            .sha256
            .parse::<Sha256Digest>()
            .map_err(|_| ManifestError::Invalid)?;
        if !Channel::Stable.allows(&version, Publication::Stable) {
            return Err(ManifestError::Prerelease);
        }
        Ok(ValidatedManifest {
            version,
            artifact: Artifact {
                digest,
                size: Some(size),
            },
        })
    }
}
