//! File operations used by preferences and updater staging.

mod json;
#[cfg(feature = "theme")]
pub mod theme;

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::path::Path;

use tempfile::NamedTempFile;

pub use self::json::{JsonError, JsonFile, JsonFormat};

/// Reads a small file or response with a one-byte overflow check.
///
/// # Errors
/// Returns an I/O error or `InvalidData` when the input exceeds the limit.
pub fn read_bounded(reader: impl Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let count = reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if u64::try_from(count).unwrap_or(u64::MAX) > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "input exceeds its size limit",
        ));
    }
    Ok(bytes)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteMode {
    CreateNew,
    Replace,
}

/// Writes and flushes a temporary sibling before making it visible at the target.
///
/// The caller supplies a trusted target path with an existing parent directory.
///
/// # Errors
/// Returns the writer's error or an I/O error from creating, flushing or committing
/// the file. With `CreateNew`, an existing target causes an error.
pub fn write_atomic<T, E>(
    target: &Path,
    mode: WriteMode,
    write: impl FnOnce(&mut File) -> Result<T, E>,
) -> Result<T, E>
where
    E: From<io::Error>,
{
    let mut temporary = NamedTempFile::new_in(parent_directory(target))?;
    let result = write(temporary.as_file_mut())?;
    temporary.as_file().sync_all()?;
    match mode {
        WriteMode::CreateNew => temporary.persist_noclobber(target),
        WriteMode::Replace => temporary.persist(target),
    }
    .map_err(|error| error.error)?;
    Ok(result)
}

fn parent_directory(target: &Path) -> &Path {
    target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// An exclusive lease on a persistent lock file.
///
/// Keep the file at a stable path. Removing it can allow a different process to
/// acquire a lock on a new file with the same name.
pub struct FileLease(File);

impl FileLease {
    /// # Errors
    /// Returns an I/O error if opening or locking fails. A busy lock returns `None`.
    pub fn try_acquire(path: &Path) -> io::Result<Option<Self>> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

impl Drop for FileLease {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
