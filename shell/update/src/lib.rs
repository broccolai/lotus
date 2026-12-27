#![forbid(unsafe_code)]

pub mod package;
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
    Settings,
    SettingsAndSignIn,
    RestartDock,
    RestartDockAndSignIn,
    NextSignIn,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Release {
    pub timing: InstallTiming,
    pub version: String,
    pub page_url: String,
    pub package: Option<package::Manifest>,
    installer_size: Option<NonZeroU64>,
    installer_url: String,
    checksum_url: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UpdateStatus {
    Current { release: Release },
    Available { current: String, release: Release },
    Ahead { current: String, release: Release },
}

#[derive(Debug)]
pub struct StagedUpdate {
    pub timing: InstallTiming,
    pub version: String,
    pub executable: PathBuf,
    pub directory: PathBuf,
    installer_digest: Sha256Digest,
    pub package: Option<package::Manifest>,
    _temporary: Option<tempfile::TempDir>,
}

impl StagedUpdate {
    pub fn installer_digest(&self) -> String {
        self.installer_digest.to_string()
    }
}

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("Invalid or incompatible Lotus update package")]
    InvalidPackage,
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
    supervisor: Option<&str>,
    channel: UpdateChannel,
) -> Result<UpdateStatus, UpdateError> {
    let current = Version::parse(current_version).map_err(UpdateError::CurrentVersion)?;
    let (latest, release) = fetch_release(channel, supervisor, &current)?;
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

struct Download<R, F> {
    source: R,
    total: Option<NonZeroU64>,
    read: u64,
    percent: u8,
    report: F,
}

impl<R: Read, F: FnMut(u8)> Read for Download<R, F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.source.read(buffer)?;
        if let Some(total) = self.total {
            self.read += count as u64;
            // Reserve the full bar for a verified artifact.
            let percent =
                u8::try_from((self.read * 100 / total.get()).min(99)).unwrap_or(99);
            if percent > self.percent {
                self.percent = percent;
                (self.report)(percent);
            }
        }
        Ok(count)
    }
}

pub fn stage(
    release: &Release,
    report: impl FnMut(u8),
) -> Result<StagedUpdate, UpdateError> {
    let client = client(Duration::from_secs(30));
    if let Some(package) = &release.package {
        package.validate(&release.version)?;
        let url = asset_url(&release.version, "update.gz");
        let input = client.stream(&url).map_err(UpdateError::Request)?;
        let artifact = package
            .archive
            .artifact()
            .map_err(|_| UpdateError::InvalidChecksum)?;
        let download = Download {
            source: input,
            total: artifact.size,
            read: 0,
            percent: 0,
            report,
        };
        let temp = tempfile::Builder::new()
            .prefix("lotus-bundle-")
            .tempdir()
            .map_err(UpdateError::Staging)?;
        let executable = temp.path().join("update.gz");
        artifact
            .stage(download, &executable, INSTALLER_DOWNLOAD_LIMIT)
            .map_err(artifact_error)?;
        return Ok(StagedUpdate {
            timing: release.timing,
            version: release.version.clone(),
            directory: temp.path().to_owned(),
            executable,
            installer_digest: artifact.digest,
            package: Some(package.clone()),
            _temporary: Some(temp),
        });
    }
    let digest = client
        .checksum(&release.checksum_url)
        .map_err(|error| match error {
            ChecksumError::Request(error) => UpdateError::Request(error),
            ChecksumError::Digest(_) => UpdateError::InvalidChecksum,
        })?;
    let installer = client
        .stream(&release.installer_url)
        .map_err(UpdateError::Request)?;
    let download = Download {
        source: installer,
        total: release.installer_size,
        read: 0,
        percent: 0,
        report,
    };
    let artifact = Artifact {
        digest,
        size: release.installer_size,
    };
    stage_installer(&release.version, release.timing, artifact, download)
}

fn stage_installer(
    version: &str,
    timing: InstallTiming,
    artifact: Artifact,
    installer: impl Read,
) -> Result<StagedUpdate, UpdateError> {
    let root = std::env::temp_dir();
    let layout = staging_layout(&root).map_err(stage_error)?;
    let directory = layout
        .stage(artifact, installer, INSTALLER_DOWNLOAD_LIMIT, |_| {
            Ok(version.as_bytes().to_vec())
        })
        .map_err(stage_error)?;
    Ok(StagedUpdate {
        timing,
        version: version.to_owned(),
        executable: layout.installer_path(&directory),
        directory,
        installer_digest: artifact.digest,
        package: None,
        _temporary: None,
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

fn asset_url(version: &str, suffix: &str) -> String {
    format!(
        "https://github.com/broccolai/lotus/releases/download/v{version}/lotus-v{version}-{suffix}"
    )
}

fn fetch_release(
    channel: UpdateChannel,
    supervisor: Option<&str>,
    current: &Version,
) -> Result<(Version, Release), UpdateError> {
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
    let installer_size = assets.installer_size;
    let timing = plan(supervisor, env!("CARGO_PKG_VERSION"), |from, flags| {
        release
            .asset(&format!(
                "lotus-v{}-from-{from}-{flags}.txt",
                release.version
            ))
            .is_some()
    });
    let version = release.version.to_string();
    let manifest_name = format!("lotus-v{version}-update.json");
    let package = if compare(current, &release.version) != ReleaseStatus::Available {
        None
    } else if let Some(url) = release.asset(&manifest_name) {
        if url != asset_url(&version, "update.json")
            || release.asset(&format!("lotus-v{version}-update.gz"))
                != Some(asset_url(&version, "update.gz").as_str())
        {
            return Err(UpdateError::InvalidPackage);
        }
        let client = client(Duration::from_secs(30));
        let info: package::Manifest =
            client
                .json(url, package::MANIFEST_LIMIT)
                .map_err(|e| match e {
                    MetadataError::Request(e) => UpdateError::Request(e),
                    MetadataError::Feed(e) => UpdateError::Metadata(e),
                })?;
        info.validate(&version)?;
        Some(info)
    } else if release.version > Version::parse("2.0.0-pre.19").expect("legacy boundary") {
        return Err(UpdateError::InvalidPackage);
    } else {
        None
    };
    let selected = Release {
        package,
        timing,
        version: release.version.to_string(),
        page_url: release.page_url,
        installer_size,
        installer_url,
        checksum_url,
    };
    Ok((release.version, selected))
}

// One compatibility asset per source tag. Require exactly one valid combination.
// An old/missing or ambiguous declaration never authorizes a live replacement.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Same,
    Compatible,
    Deferred,
}

struct Components {
    shell: Change,
    dock_changed: bool,
    settings: Change,
}

fn components(has: impl Fn(&str) -> bool) -> Option<Components> {
    use Change::{Compatible, Deferred, Same};
    let states = [("same", Same), ("live", Compatible), ("wait", Deferred)];
    let mut found = None;
    for (host, shell) in states {
        for (dock, dock_changed) in [("same", false), ("changed", true)] {
            for (ui, settings) in states {
                if has(&format!("{host}-{dock}-{ui}")) {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(Components {
                        shell,
                        dock_changed,
                        settings,
                    });
                }
            }
        }
    }
    found
}

// The running supervisor may predate the dock by several releases. Never
// infer compatibility transitively or from the selected next-sign-in version.
fn plan(
    supervisor: Option<&str>,
    dock: &str,
    has: impl Fn(&str, &str) -> bool,
) -> InstallTiming {
    let Some(host) = supervisor.and_then(|from| components(|flags| has(from, flags)))
    else {
        return InstallTiming::NextSignIn;
    };
    let Some(current) = components(|flags| has(dock, flags)) else {
        return InstallTiming::NextSignIn;
    };
    if current.dock_changed && host.shell != Change::Deferred {
        return if host.shell == Change::Same {
            InstallTiming::RestartDock
        } else {
            InstallTiming::RestartDockAndSignIn
        };
    }
    if current.settings == Change::Compatible {
        return if host.shell == Change::Same && !current.dock_changed {
            InstallTiming::Settings
        } else {
            InstallTiming::SettingsAndSignIn
        };
    }
    InstallTiming::NextSignIn
}

fn client(timeout: Duration) -> Client {
    Client::new(
        concat!("Lotus/", env!("CARGO_PKG_VERSION")),
        timeout,
        Redirects::FollowHttps,
    )
}
