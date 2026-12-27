//! Fixed, application-defined release contents. The feed never supplies file paths.
use std::fs::{self, File};
use std::io::{self, Read};
use std::num::NonZeroU64;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::{Artifact, ArtifactError, InvalidDigest};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub size: NonZeroU64,
    pub sha256: String,
}

impl Member {
    /// # Errors
    /// Rejects malformed digests before the download starts.
    pub fn artifact(&self) -> Result<Artifact, InvalidDigest> {
        Ok(Artifact {
            size: Some(self.size),
            digest: self.sha256.parse()?,
        })
    }
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("invalid package layout or length")]
    Layout,
    #[error(transparent)]
    Digest(#[from] InvalidDigest),
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

pub(super) fn leaf(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && !name.ends_with(['.', ' '])
}

/// Validated, ordered members paired with names from the application.
/// The caller owns the private staging directory and the outer transport.
pub struct Contents<'a, const N: usize> {
    names: [&'a str; N],
    files: &'a [Member; N],
    limit: NonZeroU64,
}

impl<'a, const N: usize> Contents<'a, N> {
    /// # Errors
    /// Rejects invalid names, duplicates, invalid hashes and oversized releases.
    pub fn new(
        names: [&'a str; N],
        files: &'a [Member; N],
        limit: NonZeroU64,
    ) -> Result<Self, Error> {
        let mut remaining = limit.get();
        for (i, name) in names.iter().enumerate() {
            if !leaf(name) || names[..i].iter().any(|n| n.eq_ignore_ascii_case(name)) {
                return Err(Error::Layout);
            }
            files[i].artifact()?;
            remaining = remaining
                .checked_sub(files[i].size.get())
                .ok_or(Error::Layout)?;
        }
        Ok(Self {
            names,
            files,
            limit,
        })
    }

    /// # Errors
    /// Fails on an existing destination, I/O error, truncation, extra bytes or hash mismatch.
    pub fn unpack(&self, reader: &mut impl Read, dir: &Path) -> Result<(), Error> {
        for (name, member) in self.names.iter().zip(self.files) {
            member.artifact()?.stage(
                reader.by_ref().take(member.size.get()),
                &dir.join(name),
                self.limit,
            )?;
        }
        if reader.read(&mut [0])? != 0 {
            return Err(Error::Layout);
        }
        Ok(())
    }

    /// # Errors
    /// Rejects missing, redirected, unreadable or modified files.
    pub fn verify(&self, dir: &Path) -> Result<(), Error> {
        for (name, member) in self.names.iter().zip(self.files) {
            let path = dir.join(name);
            if !plain(&path)? {
                return Err(Error::Layout);
            }
            member.artifact()?.verify(File::open(path)?, self.limit)?;
        }
        Ok(())
    }
}

/// # Errors
/// Rejects links and Windows reparse points. Check each managed path component.
pub fn plain(path: &Path) -> io::Result<bool> {
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        result => result?,
    };
    #[cfg(windows)]
    let redirected = std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0;
    #[cfg(not(windows))]
    let redirected = meta.is_symlink();
    if redirected {
        return Err(io::Error::other("redirected update path"));
    }
    Ok(true)
}

/// # Errors
/// Returns an error for redirected, missing or unreadable files.
pub fn hash(path: &Path) -> io::Result<[u8; 32]> {
    plain(path)?;
    let mut digest = Sha256::new();
    io::copy(&mut File::open(path)?, &mut digest)?;
    Ok(digest.finalize().into())
}

/// Remove a verified release only when the directory contains exactly these
/// files. Call under the product's installation lease after checking references.
///
/// # Errors
/// Fails closed on unexpected contents, shared files or inaccessible paths.
pub fn retire(dir: &Path, names: &[&str]) -> io::Result<()> {
    if !plain(dir)? || names.is_empty() || fs::read_dir(dir)?.count() != names.len() {
        return Err(io::Error::other("unexpected release contents"));
    }
    let mut handles = Vec::with_capacity(names.len());
    for (i, name) in names.iter().enumerate() {
        if !leaf(name)
            || names[..i].iter().any(|n| n.eq_ignore_ascii_case(name))
            || !plain(&dir.join(name))?
        {
            return Err(io::Error::other("unexpected release member"));
        }
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // GENERIC_READ | DELETE, with no sharing. Check all before removing any.
            options.access_mode(0x8001_0000).share_mode(0);
        }
        let file = options.open(dir.join(name))?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("expected a regular file"));
        }
        handles.push(file);
    }
    drop(handles);
    for name in names {
        fs::remove_file(dir.join(name))?;
    }
    fs::remove_dir(dir)
}
