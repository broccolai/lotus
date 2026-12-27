//! One selected release and at most one proven predecessor. Products provide
//! the process identity, launch policy and readiness signal. Persist transitions
//! under their installation lease, re-reading the record before a delayed commit.
use std::io;
use std::path::{Path, PathBuf};

use lotus_framework_storage::{JsonFile, JsonFormat, WriteMode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::Version;
use crate::package::{hash, plain};

pub type Hash = [u8; 32];

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub version: String,
    pub fixed: bool,
    pub digest: Hash,
}

/// # Errors
/// Only canonical version labels can address a child of the releases folder.
pub fn directory(root: &Path, version: &str) -> io::Result<PathBuf> {
    if version.len() > 96
        || !Version::parse(version).is_ok_and(|v| v.to_string() == version)
    {
        return Err(io::Error::other("invalid release version"));
    }
    let parent = root.join("releases");
    let dir = parent.join(version);
    plain(root)?;
    plain(&parent)?;
    plain(&dir)?;
    Ok(dir)
}

impl Release {
    /// # Errors
    /// All binaries in the application's ordered list must be readable.
    pub fn identify(
        root: &Path,
        fixed: bool,
        version: &str,
        names: &[&str],
    ) -> io::Result<Self> {
        let dir = if fixed {
            plain(root)?;
            root.to_owned()
        } else {
            directory(root, version)?
        };
        if names.is_empty() {
            return Err(io::Error::other("empty release"));
        }
        let mut digest = Sha256::new();
        for name in names {
            if !super::package::leaf(name) {
                return Err(io::Error::other("invalid release member"));
            }
            digest.update(hash(&dir.join(name))?);
        }
        Ok(Self {
            version: version.to_owned(),
            fixed,
            digest: digest.finalize().into(),
        })
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Phase<Owner> {
    Armed,
    Checking { supervisor: Owner, eligible: bool },
    Healthy,
    Failed,
    Closed,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Activation<Owner> {
    pub launcher: Hash,
    pub receipt: Option<Hash>,
    pub current: Release,
    pub prior: Option<Release>,
    pub phase: Phase<Owner>,
}

impl<Owner> Activation<Owner> {
    /// Repeated updates before readiness retain the last known good release.
    pub fn stage(
        launcher: Hash,
        receipt: Option<Hash>,
        current: Release,
        old: Option<Self>,
    ) -> Self {
        let prior = old.filter(|r| r.launcher == launcher).and_then(|r| {
            if matches!(r.phase, Phase::Healthy) {
                Some(r.current)
            } else {
                r.prior
            }
        });
        let phase = if prior.is_some() {
            Phase::Armed
        } else {
            Phase::Closed
        };
        Self {
            launcher,
            receipt,
            current,
            prior,
            phase,
        }
    }

    pub fn begin(&mut self, supervisor: Owner, pending: bool) {
        let eligible = pending && matches!(self.phase, Phase::Armed);
        self.phase = Phase::Checking {
            supervisor,
            eligible,
        };
    }

    /// The caller must also verify live selection, permissions and both images.
    pub fn predecessor(&self) -> Option<&Release> {
        let prior = self.prior.as_ref()?;
        let current = Version::parse(&self.current.version).ok()?;
        let older = Version::parse(&prior.version).ok()?;
        (!self.current.fixed && current.cmp_precedence(&older).is_gt()).then_some(prior)
    }

    pub fn fail(&mut self) -> bool {
        if !matches!(self.phase, Phase::Checking { eligible: true, .. })
            || self.predecessor().is_none()
        {
            return false;
        }
        self.phase = Phase::Failed;
        true
    }

    /// A consumed trial cannot be replayed. Save before performing recovery.
    pub fn consume_failure(&mut self) -> bool {
        if !matches!(self.phase, Phase::Failed) {
            return false;
        }
        self.phase = Phase::Closed;
        true
    }

    /// Call only after validating the exact running owner and release.
    pub fn confirm(&mut self) -> Option<Release> {
        self.phase = Phase::Healthy;
        self.prior.take()
    }
}

impl<Owner: Serialize + DeserializeOwned> Activation<Owner> {
    /// # Errors
    /// Rejects unreadable, redirected, malformed and oversized records.
    pub fn load(path: &Path) -> io::Result<Option<Self>> {
        plain(path)?;
        JsonFile::new(path)
            .with_limit(8192)
            .read::<Option<Self>>()
            .map(Option::flatten)
            .map_err(io::Error::other)
    }

    /// # Errors
    /// Returns a write error without publishing a partial record.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        plain(path)?;
        JsonFile::new(path)
            .with_limit(8192)
            .write(self, JsonFormat::Compact, WriteMode::Replace)
            .map_err(io::Error::other)
    }
}
