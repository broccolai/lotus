//! Version markers written by an installer and cleared once its runtime is ready.

use std::fs::{self, File};
use std::io;
use std::path::Path;

use lotus_framework_storage::read_bounded;
use thiserror::Error;

const MARKER_LIMIT: u64 = 256;

#[derive(Debug, Error)]
pub enum MarkerError {
    #[error("could not read the installation health marker: {0}")]
    Read(#[source] io::Error),
    #[error("the installation health marker has a different version")]
    VersionMismatch { recorded: String },
    #[error("could not clear the installation health marker: {0}")]
    Remove(#[source] io::Error),
}

/// Check that an existing marker names the expected runtime version. A missing
/// marker is allowed so that readiness can be retried after it was recorded.
///
/// # Errors
/// Returns an error for unreadable, oversized, or mismatched markers.
pub fn verify_marker(marker: &Path, version: &str) -> Result<bool, MarkerError> {
    let file = match File::open(marker) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(MarkerError::Read(error)),
    };
    let bytes = read_bounded(file, MARKER_LIMIT).map_err(MarkerError::Read)?;
    let value = std::str::from_utf8(&bytes).map_err(|error| {
        MarkerError::Read(io::Error::new(io::ErrorKind::InvalidData, error))
    })?;
    let recorded = value.trim();
    if recorded != version {
        return Err(MarkerError::VersionMismatch {
            recorded: recorded.to_owned(),
        });
    }
    Ok(true)
}

/// Clear the matching marker after the host has confirmed runtime readiness.
/// Hold the application's update lease through verification and removal.
///
/// # Errors
/// Returns an error if the marker is invalid or cannot be removed.
pub fn complete_marker(marker: &Path, version: &str) -> Result<(), MarkerError> {
    record_ready(marker, version, |error| error, || Ok(()))
}

/// Validate the marker, record runtime readiness, then clear the marker.
///
/// Hold the application's update lease across the operation. The recording
/// callback must be safe to repeat if clearing the marker fails. It also runs
/// when the marker is absent, allowing recovery to finish a journal.
///
/// # Errors
/// Returns the recording error or a marker error converted by `map_marker`.
pub fn record_ready<T, E>(
    marker: &Path,
    version: &str,
    map_marker: impl Fn(MarkerError) -> E,
    record: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let pending = verify_marker(marker, version).map_err(&map_marker)?;
    let recorded = record()?;
    if pending {
        clear_marker(marker).map_err(map_marker)?;
    }
    Ok(recorded)
}

/// Finish readiness only when the installer left a matching marker.
/// Use this if the helper was interrupted before recording installation. Hold
/// the application's update lease throughout. `None` means the marker was absent.
///
/// # Errors
/// Returns the recording error or a marker error converted by `map_marker`.
pub fn record_pending<T, E>(
    marker: &Path,
    version: &str,
    map_marker: impl Fn(MarkerError) -> E,
    record: impl FnOnce() -> Result<T, E>,
) -> Result<Option<T>, E> {
    if !verify_marker(marker, version).map_err(&map_marker)? {
        return Ok(None);
    }

    let recorded = record()?;
    clear_marker(marker).map_err(map_marker)?;
    Ok(Some(recorded))
}

fn clear_marker(marker: &Path) -> Result<(), MarkerError> {
    match fs::remove_file(marker) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(MarkerError::Remove(error)),
    }
}
