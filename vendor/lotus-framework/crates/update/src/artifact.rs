use std::fmt;
use std::io::{self, Read, Write};
use std::num::NonZeroU64;
use std::path::Path;
use std::str::FromStr;

use lotus_framework_storage::{WriteMode, write_atomic};
use sha2::{Digest, Sha256};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sha256Digest([u8; 32]);

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
#[error("expected a SHA-256 checksum with exactly 64 hexadecimal digits")]
pub struct InvalidDigest;

impl FromStr for Sha256Digest {
    type Err = InvalidDigest;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(InvalidDigest);
        }
        let mut bytes = [0; 32];
        for (index, byte) in bytes.iter_mut().enumerate() {
            let start = index * 2;
            *byte = u8::from_str_radix(&value[start..start + 2], 16)
                .map_err(|_| InvalidDigest)?;
        }
        Ok(Self(bytes))
    }
}

impl Sha256Digest {
    /// Reads the leading checksum from a `sha256sum` sidecar.
    ///
    /// # Errors
    /// Returns an error for a missing or malformed checksum.
    pub fn from_sidecar(bytes: &[u8]) -> Result<Self, InvalidDigest> {
        std::str::from_utf8(bytes)
            .map_err(|_| InvalidDigest)?
            .split_whitespace()
            .next()
            .ok_or(InvalidDigest)?
            .parse()
    }
}

impl fmt::Display for Sha256Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Artifact {
    pub digest: Sha256Digest,
    pub size: Option<NonZeroU64>,
}

#[derive(Debug, Error)]
pub enum ArtifactError {
    #[error("the installer exceeded the {limit}-byte limit")]
    TooLarge { limit: u64 },
    #[error("the installer is empty")]
    Empty,
    #[error("expected an installer of {expected} bytes, received {actual}")]
    SizeMismatch { expected: u64, actual: u64 },
    #[error("the installer did not match its published SHA-256 checksum")]
    ChecksumMismatch,
    #[error("installer I/O failed: {0}")]
    Io(#[from] io::Error),
}

impl Artifact {
    /// Verifies a stream without creating a file.
    ///
    /// # Errors
    /// Returns an error for I/O, an invalid length, or a checksum mismatch.
    pub fn verify(
        self,
        reader: impl Read,
        maximum: NonZeroU64,
    ) -> Result<u64, ArtifactError> {
        self.verify_into(reader, &mut io::sink(), self.limit(maximum)?)
    }

    /// Publishes a complete verified installer at a caller-owned path.
    ///
    /// # Errors
    /// Returns an error for I/O, an invalid length, a checksum mismatch, or an
    /// existing target. The caller supplies the path independently of feed data.
    pub fn stage(
        self,
        reader: impl Read,
        target: &Path,
        maximum: NonZeroU64,
    ) -> Result<u64, ArtifactError> {
        let limit = self.limit(maximum)?;
        write_atomic(target, WriteMode::CreateNew, |file| {
            self.verify_into(reader, file, limit)
        })
    }

    fn limit(self, maximum: NonZeroU64) -> Result<u64, ArtifactError> {
        let maximum = maximum.get();
        let limit = self.size.map_or(maximum, NonZeroU64::get);
        if limit > maximum {
            return Err(ArtifactError::TooLarge { limit: maximum });
        }
        Ok(limit)
    }

    fn verify_into(
        self,
        reader: impl Read,
        writer: &mut impl Write,
        limit: u64,
    ) -> Result<u64, ArtifactError> {
        let mut reader = reader.take(limit.saturating_add(1));
        let mut buffer = [0; 8 * 1024];
        let mut digest = Sha256::new();
        let mut size = 0_u64;

        loop {
            let count = match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            };
            let count_bytes = u64::try_from(count).unwrap_or(u64::MAX);
            size = size
                .checked_add(count_bytes)
                .ok_or(ArtifactError::TooLarge { limit })?;
            if size > limit {
                return Err(ArtifactError::TooLarge { limit });
            }
            digest.update(&buffer[..count]);
            writer.write_all(&buffer[..count])?;
        }

        if size == 0 {
            return Err(ArtifactError::Empty);
        }
        if let Some(expected) = self.size
            && size != expected.get()
        {
            return Err(ArtifactError::SizeMismatch {
                expected: expected.get(),
                actual: size,
            });
        }
        let actual = Sha256Digest(digest.finalize().into());
        if actual != self.digest {
            return Err(ArtifactError::ChecksumMismatch);
        }
        Ok(size)
    }
}
