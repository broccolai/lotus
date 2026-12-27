//! The archive is one gzip stream with a fixed file order. No network-supplied paths.
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::num::NonZeroU64;
use std::path::Path;

use flate2::bufread::GzDecoder;
use lotus_framework_update::Sha256Digest;
pub use lotus_framework_update::package::Member;
use lotus_framework_update::package::{Contents, Error as PackageError};
use serde::{Deserialize, Serialize};

use super::{INSTALLER_DOWNLOAD_LIMIT, InstallTiming, UpdateError};

pub const MANIFEST: &str = "lotus-package.json";
pub const FILES: [&str; 4] = [
    "lotus-shell.exe",
    "lotus.exe",
    "lotus-settings.exe",
    "lotus-notices.txt",
];
const EXPANDED: NonZeroU64 = NonZeroU64::new(192 * 1024 * 1024).unwrap();
pub const MANIFEST_LIMIT: u64 = 16 * 1024;

impl From<PackageError> for UpdateError {
    fn from(error: PackageError) -> Self {
        match error {
            PackageError::Layout => Self::InvalidPackage,
            PackageError::Digest(_) => Self::InvalidChecksum,
            PackageError::Artifact(error) => super::artifact_error(error),
            PackageError::Io(error) => Self::Staging(error),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Components {
    pub shell: String,
    pub dock: String,
    pub settings: String,
    pub supervisor_dock: NonZeroU64,
    pub dock_settings: NonZeroU64,
    pub profile: String,
    pub maintenance: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub version: String,
    pub platform: String,
    pub channel: String,
    pub components: Components,
    pub archive: Member,
    pub files: [Member; 4],
}

impl Manifest {
    pub fn validate(&self, expected: &str) -> Result<(), UpdateError> {
        let version =
            semver::Version::parse(expected).map_err(|_| UpdateError::InvalidPackage)?;
        let ids = &self.components;
        let channel = if version.pre.is_empty() {
            "stable"
        } else {
            "alpha"
        };
        if self.format != 1
            || self.version != expected
            || expected.len() > 96
            || version.to_string() != expected
            || self.channel != channel
            || self.platform != "windows-x86_64-26h2"
            || self.archive.size > INSTALLER_DOWNLOAD_LIMIT
            || [
                &ids.shell,
                &ids.dock,
                &ids.settings,
                &ids.profile,
                &ids.maintenance,
            ]
            .iter()
            .any(|s| s.parse::<Sha256Digest>().is_err())
        {
            return Err(UpdateError::InvalidPackage);
        }
        self.archive
            .artifact()
            .map_err(|_| UpdateError::InvalidChecksum)?;
        self.contents()?;
        Ok(())
    }

    pub fn load(dir: &Path, expected: &str) -> Result<Self, UpdateError> {
        let path = dir.join(MANIFEST);
        let bytes = lotus_framework_storage::read_bounded(
            File::open(path).map_err(UpdateError::Staging)?,
            MANIFEST_LIMIT,
        )
        .map_err(UpdateError::Staging)?;
        let info: Self =
            serde_json::from_slice(&bytes).map_err(|_| UpdateError::InvalidPackage)?;
        info.validate(expected)?;
        Ok(info)
    }

    fn contents(&self) -> Result<Contents<'_, 4>, UpdateError> {
        Ok(Contents::new(FILES, &self.files, EXPANDED)?)
    }

    pub fn verify(&self, dir: &Path) -> Result<(), UpdateError> {
        self.validate(&self.version)?;
        self.contents()?.verify(dir)?;
        Ok(())
    }

    /// Destination is a private, empty sibling of the final version.
    pub fn unpack(&self, archive: &Path, dir: &Path) -> Result<(), UpdateError> {
        self.validate(&self.version)?;
        let mut file = File::open(archive).map_err(UpdateError::Staging)?;
        self.archive
            .artifact()
            .map_err(|_| UpdateError::InvalidChecksum)?
            .verify(&mut file, INSTALLER_DOWNLOAD_LIMIT)
            .map_err(super::artifact_error)?;
        io::Seek::rewind(&mut file).map_err(UpdateError::Staging)?;
        let mut decoder = GzDecoder::new(BufReader::new(file));
        self.contents()?.unpack(&mut decoder, dir)?;
        let mut byte = [0];
        if decoder
            .into_inner()
            .read(&mut byte)
            .map_err(UpdateError::Staging)?
            != 0
        {
            return Err(UpdateError::InvalidPackage);
        }
        fs::write(
            dir.join(MANIFEST),
            serde_json::to_vec(self)
                .map_err(io::Error::other)
                .map_err(UpdateError::Staging)?,
        )
        .map_err(UpdateError::Staging)
    }
}

pub struct Running<'a> {
    pub host: &'a Components,
    pub dock: &'a Components,
    pub settings: &'a Components,
    pub trials: bool,
}

impl Running<'_> {
    pub fn plan(&self, next: &Components) -> InstallTiming {
        let shell = self.host.shell != next.shell
            || self.host.supervisor_dock != next.supervisor_dock;
        let dock = self.dock.dock != next.dock
            || self.dock.dock_settings != next.dock_settings
            || self.dock.supervisor_dock != next.supervisor_dock;
        if [self.host, self.dock, self.settings]
            .iter()
            .any(|c| c.profile != next.profile || c.maintenance != next.maintenance)
        {
            return InstallTiming::NextSignIn;
        }
        if dock && self.trials && self.host.supervisor_dock == next.supervisor_dock {
            if shell {
                InstallTiming::RestartDockAndSignIn
            } else {
                InstallTiming::RestartDock
            }
        } else if self.dock.dock_settings == next.dock_settings
            && self.settings.settings != next.settings
        {
            if shell || dock {
                InstallTiming::SettingsAndSignIn
            } else {
                InstallTiming::Settings
            }
        } else if !shell && !dock && self.settings.settings == next.settings {
            InstallTiming::Settings
        } else {
            InstallTiming::NextSignIn
        }
    }
}

#[cfg(test)]
mod tests;
