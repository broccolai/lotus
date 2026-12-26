//! All transitions use the update journal lease. Only a current supervisor can
//! finish Checking. Losing that process loses the right to report failure.
//! A legacy root can delegate to a participating payload. Only the selected
//! direct child may recover, and only to a confirmed versioned predecessor.
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use lotus_framework_storage::{JsonFile, JsonFormat, WriteMode, read_bounded};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows::Win32::System::Com::CoCreateGuid;

use super::{
    DOCK, Error, RECEIPT, SHELL, Selection, installed_root, paths_equal, payload,
    selection, write_selection,
};
use crate::desktop::host;
use crate::update::{
    POST_INSTALL_HEALTH_MARKER_NAME as MARKER, lock_update_journal, owner,
};

const PREPARED: &str = "lotus-rollback.next.json";
const STATE: &str = "lotus-rollback.json";
const VERSION: &str = env!("CARGO_PKG_VERSION");
type Hash = [u8; 32];

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Release {
    version: String,
    fixed: bool,
    digest: Hash,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
enum Phase {
    Armed,
    Checking {
        supervisor: owner::UpdateOwner,
        eligible: bool,
    },
    Healthy,
    Failed,
    Closed,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    launcher: Hash,
    receipt: Option<Hash>,
    current: Release,
    prior: Option<Release>,
    phase: Phase,
}

fn delivery(error: impl std::fmt::Display) -> Error {
    Error::Delivery(error.to_string())
}

pub(super) fn plain(path: &Path) -> Result<bool, Error> {
    match path.symlink_metadata() {
        Ok(m) if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 => {
            Err(Error::InvalidSource)
        }
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(delivery(e)),
    }
}

fn hash(path: &Path) -> Result<Hash, Error> {
    plain(path)?;
    let mut file = File::open(path).map_err(delivery)?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 8192];
    loop {
        let n = file.read(&mut buffer).map_err(delivery)?;
        if n == 0 {
            return Ok(digest.finalize().into());
        }
        digest.update(&buffer[..n]);
    }
}

fn directory(root: &Path, fixed: bool, version: &str) -> Result<PathBuf, Error> {
    plain(root)?;
    if fixed {
        return Ok(root.to_owned());
    }
    plain(&root.join("releases"))?;
    let dir = payload(root, version)?;
    plain(&dir)?;
    Ok(dir)
}

fn identify(root: &Path, fixed: bool, version: &str) -> Result<Release, Error> {
    let dir = directory(root, fixed, version)?;
    let mut digest = Sha256::new();
    for name in [SHELL, DOCK, "lotus-settings.exe"] {
        digest.update(hash(&dir.join(name))?);
    }
    Ok(Release {
        version: version.to_owned(),
        fixed,
        digest: digest.finalize().into(),
    })
}

impl Release {
    fn pending(&self, root: &Path) -> Result<bool, Error> {
        let marker = directory(root, self.fixed, &self.version)?.join(MARKER);
        if !plain(&marker)? {
            return Ok(false);
        }
        let bytes =
            read_bounded(File::open(marker).map_err(delivery)?, 256).map_err(delivery)?;
        if bytes != self.version.as_bytes() {
            return Err(Error::InvalidSource);
        }
        Ok(true)
    }

    fn matches(&self, root: &Path, pending: bool) -> Result<bool, Error> {
        Ok(self.pending(root)? == pending
            && *self == identify(root, self.fixed, &self.version)?)
    }
}

// Canonical pre.13 bytes can identify a healthy baseline. Only a new writer's
// generation can identify a failure trial. Unknown routing cannot round-trip.
pub(super) fn receipt(root: &Path) -> Result<Option<Hash>, Error> {
    let path = root.join(RECEIPT);
    if !plain(&path)? {
        return Ok(None);
    }
    let bytes =
        read_bounded(File::open(path).map_err(delivery)?, 4096).map_err(delivery)?;
    let selected: Selection = serde_json::from_slice(&bytes).map_err(delivery)?;
    if selected.generation.as_ref().is_some_and(String::is_empty)
        || serde_json::to_vec(&selected).map_err(delivery)? != bytes
    {
        return Err(Error::InvalidSource);
    }
    Ok(Some(Sha256::digest(bytes).into()))
}

fn read(root: &Path) -> Result<Option<Record>, Error> {
    plain(root)?;
    let current = load(root, STATE)?;
    if plain(&root.join(PREPARED))?
        && let Some(prepared) = load(root, PREPARED)?
        && current
            .as_ref()
            .is_none_or(|c| c.receipt != prepared.receipt)
        && prepared.selected(root)?
    {
        return Ok(Some(prepared));
    }
    Ok(current)
}

fn load(root: &Path, name: &str) -> Result<Option<Record>, Error> {
    let path = root.join(name);
    plain(&path)?;
    JsonFile::new(&path)
        .with_limit(8192)
        .read::<Option<Record>>()
        .map(Option::flatten)
        .map_err(delivery)
}

impl Record {
    fn save(&self, root: &Path) -> Result<(), Error> {
        self.store(root, STATE)
    }

    fn store(&self, root: &Path, name: &str) -> Result<(), Error> {
        let path = root.join(name);
        plain(&path)?;
        JsonFile::new(&path)
            .with_limit(8192)
            .write(self, JsonFormat::Compact, WriteMode::Replace)
            .map_err(delivery)
    }

    fn selected(&self, root: &Path) -> Result<bool, Error> {
        Ok(self.receipt == receipt(root)?
            && self.current.fixed == self.receipt.is_none()
            && (self.current.fixed
                || selection(root)?.is_some_and(|s| s.version == self.current.version))
            && self.launcher == hash(&root.join(SHELL))?)
    }

    fn fallback(&self, root: &Path) -> Result<Option<&Release>, Error> {
        let Some(prior) = &self.prior else {
            return Ok(None);
        };
        let parse = |s: &str| semver::Version::parse(s).map_err(delivery);
        Ok((!self.current.fixed
            && parse(&self.current.version)?
                .cmp_precedence(&parse(&prior.version)?)
                .is_gt()
            && self.selected(root)?
            && selection(root)?.is_some_and(|s| s.generation.is_some())
            && self.current.matches(root, true)?
            && prior.matches(root, false)?)
        .then_some(prior))
    }
}

pub(super) fn generation() -> Result<String, Error> {
    // SAFETY: CoCreateGuid has no input pointers or apartment requirement.
    Ok(format!(
        "{:?}",
        unsafe { CoCreateGuid() }.map_err(delivery)?
    ))
}

pub(super) fn publish(root: &Path, mut next: Selection) -> Result<(), Error> {
    let record = prepare(root, &mut next)?;
    commit(root, &next, &record)
}

pub(super) fn prepare(root: &Path, next: &mut Selection) -> Result<Record, Error> {
    next.generation = Some(generation()?);
    // Preserve the committed generation until the single boot pointer flips.
    // If a previous commit stopped mid-promotion, finish it before reusing PREPARED.
    plain(&root.join(STATE))?;
    let mut prior = None;
    if let Some(old) = read(root)?
        && old.selected(root)?
    {
        if plain(&root.join(PREPARED))? {
            old.save(root)?;
        }
        prior = if old.phase == Phase::Healthy {
            Some(old.current)
        } else {
            old.prior
        };
    }
    let current = identify(root, false, &next.version)?;
    if !current.pending(root)? {
        return Err(Error::InvalidSource);
    }
    let record = Record {
        launcher: hash(&root.join(SHELL))?,
        receipt: Some(Sha256::digest(serde_json::to_vec(&next).map_err(delivery)?).into()),
        current,
        phase: if prior.is_some() {
            Phase::Armed
        } else {
            Phase::Closed
        },
        prior,
    };
    Ok(record)
}

pub(super) fn commit(root: &Path, next: &Selection, record: &Record) -> Result<(), Error> {
    record.store(root, PREPARED)?;
    write_selection(root, next)?;
    match record.save(root) {
        Ok(()) => {
            let _ = fs::remove_file(root.join(PREPARED));
        }
        Err(error) => crate::diagnostics::record_error("update.rollback_arm", &error),
    }
    Ok(())
}

/// Held by the sign-in event loop only until a responsive frame, intentional
/// restart or uncertain replacement. Never reconstruct this token on disk.
pub struct StartupAttempt {
    root: PathBuf,
    record: Record,
}

impl StartupAttempt {
    pub fn begin(dock: &Path) -> Result<Option<Self>, Error> {
        let exe = std::env::current_exe().map_err(Error::CurrentExecutable)?;
        let Some(root) = installed_root(&exe) else {
            return Ok(None);
        };
        let _lock = lock_update_journal()?;
        let fixed = paths_equal(&exe, &root.join(SHELL));
        if !paths_equal(dock, &exe.with_file_name(DOCK))
            || fixed != selection(&root)?.is_none()
        {
            return Ok(None);
        }
        // No versioned process can start or replace a trial by direct invocation.
        // The old launcher waits for this child throughout the sign-in.
        let old = if fixed {
            read(&root).ok().flatten()
        } else {
            read(&root)?
        };
        if old.as_ref().is_some_and(|r| {
            r.phase == Phase::Healthy
                && r.current.version == VERSION
                && r.current.fixed == fixed
                && !dock.with_file_name(MARKER).exists()
        }) {
            return Ok(None);
        }
        if !fixed
            && (owner::launched_by(&root.join(SHELL)).is_none()
                || !paths_equal(&exe, &payload(&root, VERSION)?.join(SHELL))
                || selection(&root)?.is_none_or(|s| s.version != VERSION))
        {
            return Ok(None);
        }
        let mut record = if fixed || old.is_none() {
            Record {
                launcher: hash(&root.join(SHELL))?,
                current: identify(&root, fixed, VERSION)?,
                receipt: receipt(&root)?,
                prior: None,
                phase: Phase::Closed,
            }
        } else {
            let Some(mut r) = old else {
                return Ok(None);
            };
            if r.phase == Phase::Failed {
                return Ok(None);
            }
            // Publication may have stopped between committing the receipt
            // and arming it. A matching launcher can observe fresh health
            // for this generation, but cannot reconstruct a failure trial.
            let selected = receipt(&root)?;
            if r.phase == Phase::Closed && r.receipt != selected {
                r.receipt = selected;
                r.current = identify(&root, false, VERSION)?;
                r.prior = None;
            }
            if r.current.version != VERSION
                || !r.selected(&root)?
                || r.current != identify(&root, false, VERSION)?
            {
                return Ok(None);
            }
            r
        };
        // Publication established the predecessor. Validate it again only
        // on terminal failure and consumption, off the successful boot path.
        let eligible = record.phase == Phase::Armed && record.current.pending(&root)?;
        let supervisor =
            owner::capture_owner(std::process::id())?.ok_or(Error::InvalidSource)?;
        record.phase = Phase::Checking {
            supervisor,
            eligible,
        };
        record.save(&root)?;
        Ok(Some(Self { root, record }))
    }

    pub fn replacement_matches(&self, dock: &Path) -> bool {
        directory(&self.root, self.record.current.fixed, VERSION)
            .is_ok_and(|dir| paths_equal(dock, &dir.join(DOCK)))
            && self.record.selected(&self.root).unwrap_or(false)
            && self
                .record
                .current
                .matches(&self.root, true)
                .unwrap_or(false)
    }

    pub fn exhausted(self) -> Result<(), Error> {
        let _lock = lock_update_journal()?;
        let mut record = self.record;
        if matches!(record.phase, Phase::Checking { eligible: true, .. })
            && read(&self.root)?.as_ref() == Some(&record)
            && record.fallback(&self.root)?.is_some()
            && !host::ending_session()
            && !crate::desktop::dock_blocked()
        {
            record.phase = Phase::Failed;
            record.save(&self.root)?;
        }
        Ok(())
    }
}

pub(in crate::update) fn checking() -> Result<Option<PathBuf>, Error> {
    let exe = std::env::current_exe().map_err(Error::CurrentExecutable)?;
    let Some(root) = installed_root(&exe) else {
        return Ok(None);
    };
    let Some(record) = read(&root)? else {
        return Ok(None);
    };
    let Phase::Checking { supervisor, .. } = record.phase else {
        return Ok(None);
    };
    let pid = std::env::var("LOTUS_STANDALONE_SUPERVISOR")
        .ok()
        .and_then(|s| s.parse().ok());
    if record.current.version == VERSION
        && paths_equal(
            &exe,
            &directory(&root, record.current.fixed, VERSION)?.join(DOCK),
        )
        && let Some(pid) = pid
        && owner::capture_owner(pid)? == Some(supervisor)
        && crate::applications::window_tracker::process_image_path(pid)
            .is_some_and(|p| paths_equal(&p, &exe.with_file_name(SHELL)))
        && record.selected(&root)?
    {
        return Ok(Some(root));
    }
    Ok(None)
}

pub(super) fn healthy(root: &Path) -> Result<bool, Error> {
    let Some(record) = read(root)? else {
        return Ok(false);
    };
    Ok(record.phase == Phase::Healthy
        && record.current.version == VERSION
        && record.prior.is_none()
        && record.selected(root)?
        && !record.current.pending(root)?)
}

pub(in crate::update) fn confirm() -> Result<(), Error> {
    if let Some(root) = checking()?
        && let Some(mut record) = read(&root)?
        && record.current == identify(&root, record.current.fixed, VERSION)?
        && host::Supervisor::inherited().is_some_and(|s| s.update_ready())
    {
        // Both a cleared marker and the exact pending version are valid
        // for a new positive readiness signal.
        record.current.pending(&root)?;
        record.phase = Phase::Healthy;
        record.prior = None;
        record.save(&root)?;
        return Ok(());
    }
    Err(Error::StaleHealthCompletion)
}

/// Reject a directly invoked trial before it can claim sign-in permission.
/// A recovered healthy child is allowed to start, but cannot forward again.
pub fn failed_startup(launcher: &Path) -> Result<bool, Error> {
    let Some(root) = installed_root(launcher) else {
        return Ok(false);
    };
    let Ok(Some(record)) = read(&root) else {
        return Ok(false);
    };
    if !matches!(record.phase, Phase::Armed | Phase::Failed)
        || !record.selected(&root).unwrap_or(false)
    {
        return Ok(false);
    }
    let exe = std::env::current_exe().map_err(Error::CurrentExecutable)?;
    if !paths_equal(launcher, &root.join(SHELL))
        || (!paths_equal(&exe, launcher)
            && (record.current.version != VERSION
                || !paths_equal(&exe, &payload(&root, VERSION)?.join(SHELL))
                || owner::launched_by(launcher).is_none()))
    {
        return Err(Error::InvalidSource);
    }
    Ok(record.phase == Phase::Failed)
}

/// Called under profile, maintenance, dock, supervisor and permission leases.
/// Return the exact promoted shell. A versioned child never redispatches an
/// arbitrary later selection, and cannot promote to the running fixed root.
pub fn recover_startup(
    launcher: &Path,
    permitted: impl Fn() -> bool,
) -> Result<Option<PathBuf>, Error> {
    let exe = std::env::current_exe().map_err(Error::CurrentExecutable)?;
    let Some(root) = installed_root(&exe) else {
        return Ok(None);
    };
    if !paths_equal(launcher, &root.join(SHELL)) {
        return Ok(None);
    }
    let _lock = lock_update_journal()?;
    let Some(mut record) = read(&root)? else {
        return Ok(None);
    };
    if record.phase != Phase::Failed || !record.selected(&root)? || !permitted() {
        return Ok(None);
    }
    let parent = if paths_equal(&exe, launcher) {
        None
    } else {
        if record.current.fixed
            || record.current.version != VERSION
            || !paths_equal(&exe, &payload(&root, VERSION)?.join(SHELL))
            || record.prior.as_ref().is_none_or(|p| p.fixed)
            || record.current != identify(&root, false, VERSION)?
        {
            return Ok(None);
        }
        let Some(parent) = owner::launched_by(launcher) else {
            return Ok(None);
        };
        Some(parent)
    };
    record.phase = Phase::Closed;
    record.save(&root)?;
    let Some(prior) = record.fallback(&root)? else {
        return Ok(None);
    };
    let target = directory(&root, prior.fixed, &prior.version)?.join(SHELL);
    if !record.selected(&root)?
        || !permitted()
        || parent.is_some_and(|p| !p.is_running().unwrap_or(false))
    {
        return Ok(None);
    }
    if prior.fixed {
        if prior.version != VERSION {
            return Ok(None);
        }
        fs::remove_file(root.join(RECEIPT)).map_err(delivery)?;
    } else {
        write_selection(
            &root,
            &Selection {
                generation: Some(generation()?),
                version: prior.version.clone(),
                restart_dock: false,
                previous_dock: None,
                settings_for_dock: None,
                shell_pending: Some(false),
            },
        )?;
    }
    // The predecessor already passed full health. A crash here leaves a
    // closed trial, never a reverse trial or a second promotion.
    let restored = Record {
        launcher: record.launcher,
        receipt: receipt(&root)?,
        current: prior.clone(),
        prior: None,
        phase: Phase::Healthy,
    };
    restored.save(&root)?;
    Ok(Some(target))
}

#[cfg(test)]
mod tests {
    use super::{
        DOCK, MARKER, PREPARED, Phase, Record, SHELL, Selection, fs, hash, identify,
        prepare, read, write_selection,
    };
    use crate::update::InstallTiming;

    #[test]
    fn interrupted_commit_follows_exact_boot_pointer() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let version = "2.0.0-pre.21";
        let dir = root.join("releases").join(version);
        fs::create_dir_all(&dir).unwrap();
        for name in [SHELL, DOCK, "lotus-settings.exe"] {
            fs::write(root.join(name), name).unwrap();
            fs::write(dir.join(name), version).unwrap();
        }
        fs::write(dir.join(MARKER), version).unwrap();
        let baseline = Record {
            launcher: hash(&root.join(SHELL)).unwrap(),
            receipt: None,
            current: identify(root, true, "2.0.0-pre.20").unwrap(),
            prior: None,
            phase: Phase::Healthy,
        };
        baseline.save(root).unwrap();
        let mut route =
            Selection::for_update(version.into(), InstallTiming::RestartDock, None);
        let mut next = prepare(root, &mut route).unwrap();
        next.store(root, PREPARED).unwrap();
        assert_eq!(read(root).unwrap(), Some(baseline.clone()));
        write_selection(root, &route).unwrap();
        assert_eq!(read(root).unwrap(), Some(next.clone()));
        assert_eq!(next.fallback(root).unwrap(), Some(&baseline.current));
        next.phase = Phase::Failed;
        next.save(root).unwrap();
        assert_eq!(read(root).unwrap(), Some(next));
    }
}
