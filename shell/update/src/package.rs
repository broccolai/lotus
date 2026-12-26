//! The archive is one gzip stream with a fixed file order. No network-supplied paths.
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::num::NonZeroU64;
use std::path::Path;

use flate2::bufread::GzDecoder;
use lotus_framework_update::{Artifact, Sha256Digest};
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

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub size: NonZeroU64,
    pub sha256: String,
}

impl Member {
    pub(super) fn artifact(&self) -> Result<Artifact, UpdateError> {
        let digest = self
            .sha256
            .parse()
            .map_err(|_| UpdateError::InvalidChecksum)?;
        Ok(Artifact {
            size: Some(self.size),
            digest,
        })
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
        self.archive.artifact()?;
        let mut remaining = EXPANDED.get();
        for file in &self.files {
            file.artifact()?;
            remaining = remaining
                .checked_sub(file.size.get())
                .ok_or(UpdateError::InvalidPackage)?;
        }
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

    pub fn verify(&self, dir: &Path) -> Result<(), UpdateError> {
        self.validate(&self.version)?;
        for (name, entry) in FILES.iter().zip(&self.files) {
            let file = File::open(dir.join(name)).map_err(UpdateError::Staging)?;
            entry
                .artifact()?
                .verify(file, EXPANDED)
                .map_err(super::artifact_error)?;
        }
        Ok(())
    }

    /// Destination is a private, empty sibling of the final version.
    pub fn unpack(&self, archive: &Path, dir: &Path) -> Result<(), UpdateError> {
        self.validate(&self.version)?;
        let mut file = File::open(archive).map_err(UpdateError::Staging)?;
        self.archive
            .artifact()?
            .verify(&mut file, INSTALLER_DOWNLOAD_LIMIT)
            .map_err(super::artifact_error)?;
        io::Seek::rewind(&mut file).map_err(UpdateError::Staging)?;
        let mut decoder = GzDecoder::new(BufReader::new(file));
        for (name, entry) in FILES.iter().zip(&self.files) {
            entry
                .artifact()?
                .stage(
                    decoder.by_ref().take(entry.size.get()),
                    &dir.join(name),
                    EXPANDED,
                )
                .map_err(super::artifact_error)?;
        }
        let mut byte = [0];
        if decoder.read(&mut byte).map_err(UpdateError::Staging)? != 0
            || decoder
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
