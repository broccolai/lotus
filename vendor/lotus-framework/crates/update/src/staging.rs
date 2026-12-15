use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write as _};
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use lotus_framework_storage::{WriteMode, read_bounded, write_atomic};
use thiserror::Error;

use crate::{Artifact, ArtifactError};

const MARKER_LIMIT: u64 = 64 * 1024;

/// On-disk layout for one app's installers and their ownership markers.
pub struct StageLayout<'a> {
    root: &'a Path,
    prefix: &'a str,
    installer: String,
    helper: String,
    marker: String,
}

#[derive(Debug, Error)]
pub enum StageError {
    #[error("invalid update staging name")]
    Layout,
    #[error("update staging directory: {0}")]
    Directory(#[from] io::Error),
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
    #[error("update staging marker: {0}")]
    Marker(#[source] io::Error),
}

impl<'a> StageLayout<'a> {
    /// `app` names the installer and marker. The prefix identifies owned directories.
    /// The application supplies a trusted staging root and names.
    ///
    /// # Errors
    /// Rejects empty names and characters outside ASCII letters, digits and hyphens.
    pub fn new(root: &'a Path, app: &str, prefix: &'a str) -> Result<Self, StageError> {
        if ![app, prefix].into_iter().all(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        }) {
            return Err(StageError::Layout);
        }
        Ok(Self {
            root,
            prefix,
            installer: format!("{app}-setup.exe"),
            helper: format!("{app}-update-helper.exe"),
            marker: format!("{app}-update.staged"),
        })
    }

    pub fn installer_path(&self, directory: &Path) -> PathBuf {
        directory.join(&self.installer)
    }

    /// Read an existing stage's bounded ownership marker.
    ///
    /// # Errors
    /// Rejects invalid stages and missing, linked or oversized markers.
    pub fn read_marker(&self, directory: &Path) -> io::Result<Vec<u8>> {
        let directory = self.resolve_directory(directory)?;
        self.read_resolved_marker(&directory)
    }

    /// Clean an app-owned stage after its installer and helper have exited.
    /// Only the installer, helper, helper-ready file and marker may be removed.
    ///
    /// # Errors
    /// Rejects invalid directories and markers. Leaves unknown
    /// files and the ownership marker in place so cleanup can be retried.
    pub fn cleanup(
        &self,
        directory: &Path,
        validate_marker: impl FnOnce(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let directory = match directory.symlink_metadata() {
            Ok(_) => self.resolve_directory(directory)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        let files = [self.installer.as_str(), self.helper.as_str(), "ready"];
        let marker = self.read_resolved_marker(&directory)?;
        validate_marker(&marker)?;
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            let name = entry.file_name();
            if name != self.marker.as_str() && !files.iter().any(|file| name == *file) {
                return Err(io::Error::other(
                    "the staging directory contains an unknown file",
                ));
            }
            let metadata = entry.path().symlink_metadata()?;
            if !metadata.is_file() || is_link(&metadata) {
                return Err(io::Error::other("expected a regular staging file"));
            }
        }
        for file in files {
            match fs::remove_file(directory.join(file)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        fs::remove_file(directory.join(&self.marker))?;
        if let Err(error) = fs::remove_dir(&directory) {
            if let Ok(path) = self.resolve_directory(&directory) {
                write_atomic(&path.join(&self.marker), WriteMode::CreateNew, |file| {
                    file.write_all(&marker)
                })?;
            }
            return Err(error);
        }
        Ok(())
    }

    /// Write a verified installer and publish its marker last.
    ///
    /// # Errors
    /// Returns an error on directory creation, failed installer verification, or an
    /// invalid or unwritable marker. An incomplete attempt has no committed marker.
    pub fn stage(
        &self,
        artifact: Artifact,
        reader: impl Read,
        maximum: NonZeroU64,
        marker: impl FnOnce(&Path) -> io::Result<Vec<u8>>,
    ) -> Result<PathBuf, StageError> {
        fs::create_dir_all(self.root)?;
        let directory = tempfile::Builder::new()
            .prefix(self.prefix)
            .tempdir_in(self.root)?
            .keep();
        let result = self.write_stage(&directory, artifact, reader, maximum, marker);
        if result.is_err()
            && let Ok(path) = self.resolve_directory(&directory)
        {
            let _ = fs::remove_dir(path);
        }
        result.map(|()| directory)
    }

    fn write_stage(
        &self,
        directory: &Path,
        artifact: Artifact,
        reader: impl Read,
        maximum: NonZeroU64,
        marker: impl FnOnce(&Path) -> io::Result<Vec<u8>>,
    ) -> Result<(), StageError> {
        let path = self.resolve_directory(directory)?;
        let bytes = marker(directory).map_err(StageError::Marker)?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MARKER_LIMIT {
            return Err(StageError::Marker(io::Error::new(
                io::ErrorKind::InvalidData,
                "marker exceeds its size limit",
            )));
        }
        let installer = self.installer_path(&path);
        artifact.stage(reader, &installer, maximum)?;
        let result = write_atomic(&path.join(&self.marker), WriteMode::CreateNew, |file| {
            file.write_all(&bytes)
        });
        if result.is_err() {
            let _ = fs::remove_file(installer);
        }
        result.map_err(StageError::Marker)
    }

    /// Resolve an existing stage before opening its files or cleaning it up.
    ///
    /// # Errors
    /// Rejects paths outside the staging root, wrong names, and links or reparse points.
    pub fn resolve_directory(&self, directory: &Path) -> io::Result<PathBuf> {
        let root = self.root.canonicalize()?;
        let metadata = directory.symlink_metadata()?;
        let resolved = directory.canonicalize()?;
        if !metadata.is_dir()
            || is_link(&metadata)
            || resolved.parent() != Some(root.as_path())
            || !resolved
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(self.prefix))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unrecognized staging directory",
            ));
        }
        Ok(resolved)
    }

    /// Validate the app-specific marker and reverify the installer before handoff.
    ///
    /// # Errors
    /// Returns an error for an unrecognized directory, invalid marker, or failed
    /// installer verification.
    pub fn verify(
        &self,
        directory: &Path,
        artifact: Artifact,
        maximum: NonZeroU64,
        validate_marker: impl FnOnce(&[u8]) -> io::Result<()>,
    ) -> Result<(), StageError> {
        self.verified_installer(directory, artifact, maximum, validate_marker)
            .map(|_| ())
    }

    /// Reverify the marker and installer, and return the checked installer path.
    /// Call this immediately before launch and use the returned path.
    ///
    /// # Errors
    /// Returns an error for an unrecognized directory, invalid marker, or failed
    /// installer verification.
    pub fn verified_installer(
        &self,
        directory: &Path,
        artifact: Artifact,
        maximum: NonZeroU64,
        validate_marker: impl FnOnce(&[u8]) -> io::Result<()>,
    ) -> Result<PathBuf, StageError> {
        let directory = self.resolve_directory(directory)?;
        let marker = self
            .read_resolved_marker(&directory)
            .map_err(StageError::Marker)?;
        validate_marker(&marker).map_err(StageError::Marker)?;
        let installer = self.installer_path(&directory);
        let file = open_regular(&installer).map_err(ArtifactError::from)?;
        artifact.verify(file, maximum)?;
        Ok(installer)
    }

    fn read_resolved_marker(&self, directory: &Path) -> io::Result<Vec<u8>> {
        read_bounded(open_regular(&directory.join(&self.marker))?, MARKER_LIMIT)
    }
}

fn open_regular(path: &Path) -> io::Result<File> {
    let metadata = path.symlink_metadata()?;
    if !metadata.is_file() || is_link(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular staging file",
        ));
    }
    File::open(path)
}

fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;

        const REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    metadata.file_type().is_symlink()
}
