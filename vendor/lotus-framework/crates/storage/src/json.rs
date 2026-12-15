use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

use super::{WriteMode, parent_directory, read_bounded, write_atomic};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JsonFormat {
    Compact,
    Pretty,
    PrettyLine,
}

#[derive(Debug, Error)]
pub enum JsonError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl From<JsonError> for io::Error {
    fn from(error: JsonError) -> Self {
        match error {
            JsonError::Io(error) => error,
            JsonError::Json(error) => error.into(),
        }
    }
}

/// A typed JSON file at a caller-owned path.
pub struct JsonFile<'a> {
    path: &'a Path,
    limit: Option<u64>,
}

impl<'a> JsonFile<'a> {
    pub const fn new(path: &'a Path) -> Self {
        Self { path, limit: None }
    }

    /// Set the maximum encoded length for both reading and writing.
    #[must_use]
    pub const fn with_limit(mut self, bytes: u64) -> Self {
        self.limit = Some(bytes);
        self
    }

    /// Return `None` for a missing file. The host decides how to initialize it.
    ///
    /// # Errors
    /// Returns an error on I/O, an oversized file, or invalid JSON.
    pub fn read<T: DeserializeOwned>(&self) -> Result<Option<T>, JsonError> {
        let mut file = match File::open(self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let bytes = if let Some(limit) = self.limit {
            read_bounded(file, limit)?
        } else {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            bytes
        };
        Ok(Some(serde_json::from_slice(&bytes)?))
    }

    /// Encode the record, create its parent directories and commit it atomically.
    ///
    /// # Errors
    /// Returns an error on encoding failure, an oversized record, or I/O.
    /// An existing target causes an error in `CreateNew` mode.
    pub fn write<T: Serialize + ?Sized>(
        &self,
        value: &T,
        format: JsonFormat,
        mode: WriteMode,
    ) -> Result<(), JsonError> {
        let mut bytes = match format {
            JsonFormat::Compact => serde_json::to_vec(value)?,
            JsonFormat::Pretty | JsonFormat::PrettyLine => {
                serde_json::to_vec_pretty(value)?
            }
        };
        if format == JsonFormat::PrettyLine {
            bytes.push(b'\n');
        }
        if self
            .limit
            .is_some_and(|limit| u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "JSON document exceeds its size limit",
            )
            .into());
        }

        fs::create_dir_all(parent_directory(self.path))?;
        write_atomic(self.path, mode, |file| file.write_all(&bytes))?;
        Ok(())
    }
}
