#![forbid(unsafe_code)]

mod release_notes;
mod worker;

use std::io::{self, Read};
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::time::Duration;

use lotus_core::settings::UpdateChannel;
pub use lotus_framework_storage::FileLease as UpdateStateLock;
use lotus_framework_update::client::{
    ChecksumError, Client, MetadataError, Redirects, RequestError,
};
use lotus_framework_update::feed::FeedError;
use lotus_framework_update::{
    Artifact, ArtifactError, Channel, Sha256Digest, StageError, StageLayout,
    UpdateStatus as ReleaseStatus, compare,
};
use semver::Version;
use thiserror::Error;
pub use worker::{UpdateResult, UpdateWorker};

const RELEASES_API: &str =
    "https://api.github.com/repos/broccolai/lotus/releases?per_page=100";
const INSTALLER_DOWNLOAD_LIMIT: NonZeroU64 = NonZeroU64::new(64 * 1024 * 1024).unwrap();
const PRODUCT: &str = "lotus";
const STAGING_PREFIX: &str = "lotus-update-";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallTiming {
    RestartDock,
    NextSignIn,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Release {
    pub timing: InstallTiming,
    pub version: String,
    pub page_url: String,
    pub notes: String,
    installer_url: String,
    checksum_url: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UpdateStatus {
    Current { release: Release },
    Available { current: String, release: Release },
    Ahead { current: String, release: Release },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedUpdate {
    pub timing: InstallTiming,
    pub version: String,
    pub executable: PathBuf,
    pub directory: PathBuf,
    installer_digest: Sha256Digest,
}

impl StagedUpdate {
    pub fn installer_digest(&self) -> String {
        self.installer_digest.to_string()
    }
}

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("Lotus has an invalid current version: {0}")]
    CurrentVersion(#[source] semver::Error),
    #[error("GitHub could not be reached: {0}")]
    Request(#[source] RequestError),
    #[error("Lotus could not read GitHub release metadata: {0}")]
    Metadata(#[source] FeedError),
    #[error("GitHub returned no eligible Lotus releases for the selected update channel")]
    NoEligibleRelease,
    #[error("the selected Lotus release is missing its {asset} asset")]
    MissingAsset { asset: String },
    #[error("GitHub returned an invalid release checksum")]
    InvalidChecksum,
    #[error("the downloaded release did not match its published SHA-256 checksum")]
    ChecksumMismatch,
    #[error("Lotus could not verify the installer: {0}")]
    Artifact(#[source] ArtifactError),
    #[error("Lotus could not stage the update: {0}")]
    Staging(#[source] io::Error),
    #[error("Lotus update work stopped unexpectedly; please try again")]
    WorkerPanicked,
}

pub fn check(
    current_version: &str,
    channel: UpdateChannel,
) -> Result<UpdateStatus, UpdateError> {
    let current = Version::parse(current_version).map_err(UpdateError::CurrentVersion)?;
    let (latest, release) = fetch_release(channel)?;
    match compare(&current, &latest) {
        ReleaseStatus::Available => Ok(UpdateStatus::Available {
            current: current.to_string(),
            release,
        }),
        ReleaseStatus::Current => Ok(UpdateStatus::Current { release }),
        ReleaseStatus::Ahead => Ok(UpdateStatus::Ahead {
            current: current.to_string(),
            release,
        }),
    }
}

pub fn stage(release: &Release) -> Result<StagedUpdate, UpdateError> {
    let client = client(Duration::from_secs(30));
    let digest = client
        .checksum(&release.checksum_url)
        .map_err(|error| match error {
            ChecksumError::Request(error) => UpdateError::Request(error),
            ChecksumError::Digest(_) => UpdateError::InvalidChecksum,
        })?;
    let installer = client
        .stream(&release.installer_url)
        .map_err(UpdateError::Request)?;
    stage_installer(&release.version, release.timing, digest, installer)
}

fn stage_installer(
    version: &str,
    timing: InstallTiming,
    digest: Sha256Digest,
    installer: impl Read,
) -> Result<StagedUpdate, UpdateError> {
    let root = std::env::temp_dir();
    let layout = staging_layout(&root).map_err(stage_error)?;
    let directory = layout
        .stage(
            Artifact { digest, size: None },
            installer,
            INSTALLER_DOWNLOAD_LIMIT,
            |_| Ok(version.as_bytes().to_vec()),
        )
        .map_err(stage_error)?;
    Ok(StagedUpdate {
        timing,
        version: version.to_owned(),
        executable: layout.installer_path(&directory),
        directory,
        installer_digest: digest,
    })
}

pub fn verify_staged_installer(
    directory: &Path,
    version: &str,
    checksum: &str,
) -> Result<PathBuf, UpdateError> {
    let digest = checksum.parse().map_err(|_| UpdateError::InvalidChecksum)?;
    let root = std::env::temp_dir();
    staging_layout(&root)
        .map_err(stage_error)?
        .verified_installer(
            directory,
            Artifact { digest, size: None },
            INSTALLER_DOWNLOAD_LIMIT,
            |marker| {
                if marker == version.as_bytes() {
                    Ok(())
                } else {
                    Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "the staged update version changed",
                    ))
                }
            },
        )
        .map_err(stage_error)
}

pub fn staging_layout(root: &Path) -> Result<StageLayout<'_>, StageError> {
    StageLayout::new(root, PRODUCT, STAGING_PREFIX)
}

fn artifact_error(error: ArtifactError) -> UpdateError {
    match error {
        ArtifactError::ChecksumMismatch => UpdateError::ChecksumMismatch,
        error => UpdateError::Artifact(error),
    }
}

fn stage_error(error: StageError) -> UpdateError {
    match error {
        StageError::Artifact(error) => artifact_error(error),
        StageError::Directory(error) | StageError::Marker(error) => {
            UpdateError::Staging(error)
        }
        error @ StageError::Layout => UpdateError::Staging(io::Error::other(error)),
    }
}

fn fetch_release(channel: UpdateChannel) -> Result<(Version, Release), UpdateError> {
    let channel = match channel {
        UpdateChannel::Stable => Channel::Stable,
        UpdateChannel::Alpha => Channel::Alpha,
    };
    let release = client(Duration::from_secs(30))
        .github_release(RELEASES_API, channel)
        .map_err(|error| match error {
            MetadataError::Request(error) => UpdateError::Request(error),
            MetadataError::Feed(error) => UpdateError::Metadata(error),
        })?
        .ok_or(UpdateError::NoEligibleRelease)?;
    let assets = release
        .windows_assets(PRODUCT)
        .map_err(|error| UpdateError::MissingAsset { asset: error.name })?;
    let installer_url = assets.installer.to_owned();
    let checksum_url = assets.checksum.to_owned();
    let notes = release_notes::fetch(
        &release.version,
        release.notes.as_deref().unwrap_or_default(),
    );
    // Compatibility is directional. Never infer it from a version bump.
    let marker = format!(
        "lotus-v{}-dock-from-{}.txt",
        release.version,
        env!("CARGO_PKG_VERSION")
    );
    let timing = if release.asset(&marker).is_some() {
        InstallTiming::RestartDock
    } else {
        InstallTiming::NextSignIn
    };
    let selected = Release {
        timing,
        version: release.version.to_string(),
        page_url: release.page_url,
        notes,
        installer_url,
        checksum_url,
    };
    Ok((release.version, selected))
}

fn client(timeout: Duration) -> Client {
    Client::new(
        concat!("Lotus/", env!("CARGO_PKG_VERSION")),
        timeout,
        Redirects::FollowHttps,
    )
}
