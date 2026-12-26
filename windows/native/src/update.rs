mod delivery;
mod owner;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub use delivery::cleanup::uninstall_releases;
use delivery::rollback;
pub use delivery::rollback::{StartupAttempt, failed_startup, recover_startup};
pub use delivery::{
    LiveTrial, boot_payload, check_installed_update, dock_payload, installed_root,
    installed_version, pending_sign_in, settings_payload, stage_installed_update,
    start_install,
};
pub use lotus_core::settings::UpdateChannel;
use lotus_framework_storage::{JsonError, JsonFile, JsonFormat, WriteMode};
use lotus_framework_update::handoff;
use lotus_framework_update::readiness::{self, MarkerError};
pub use lotus_update::{
    InstallTiming, Release, StagedUpdate, UpdateError, UpdateResult, UpdateStatus, stage,
};
use lotus_update::{UpdateStateLock, UpdateWorker};
use owner::UpdateOwner;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::window::interaction::{WorkerSignal, WorkerWake};

const UPDATE_STATE_NAME: &str = "update-state.json";
const UPDATE_LOCK_NAME: &str = "update-state.lock";
const POST_INSTALL_HEALTH_MARKER_NAME: &str = "lotus-health.pending";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{EB208C8B-11C0-4B22-93A9-8113140647AA}_is1";
const STALE_STAGING_AGE: Duration = Duration::from_hours(24);

pub struct UpdateChecker {
    signal: WorkerSignal,
    updates_allowed: bool,
    worker: UpdateWorker,
}

impl UpdateChecker {
    pub fn new(updates_allowed: bool) -> Self {
        Self {
            signal: WorkerSignal::new(WorkerWake::Update),
            updates_allowed,
            worker: UpdateWorker::new(),
        }
    }
    pub fn start_check(
        &self,
        current_version: String,
        channel: UpdateChannel,
    ) -> Result<bool, UpdateStartError> {
        if !self.updates_allowed {
            return Err(UpdateStartError::UpdatesUnavailable);
        }
        self.worker
            .start_check(
                current_version,
                std::env::var("LOTUS_SUPERVISOR_VERSION").ok(),
                channel,
                delivery::bundle::plan_offer,
                self.wake(),
            )
            .map_err(UpdateStartError::Thread)
    }
    pub fn drain(&self) -> impl Iterator<Item = UpdateResult> + '_ {
        self.worker.drain()
    }
    pub fn wake(&self) -> impl Fn() + Send + 'static {
        let signal = self.signal.clone();
        move || signal.notify()
    }
}
impl Default for UpdateChecker {
    fn default() -> Self {
        Self::new(crate::system::startup::StartupMode::Standard.allows_update_operations())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct UpdateJournal {
    #[serde(default)]
    attempt_id: String,
    #[serde(default)]
    owner: Option<UpdateOwner>,
    #[serde(default)]
    installer_owner: Option<UpdateOwner>,
    target_version: String,
    #[serde(default)]
    installer_digest: Option<String>,
    source_executable: PathBuf,
    staging_directory: PathBuf,
    phase: UpdatePhase,
    diagnostic: Option<String>,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
enum UpdatePhase {
    Prepared,
    InstallerRunning,
    RuntimeReady,
    Failed,
}

#[derive(Clone, Debug)]
pub struct PostInstallHealthCheck {
    attempt_id: Option<String>,
    expected_version: String,
}

pub fn live_install() -> bool {
    is_installed().unwrap_or(false)
        && crate::desktop::host::Supervisor::inherited().is_some_and(|s| s.active_sign_in())
}

pub fn is_installed() -> Result<bool, UpdateInstallError> {
    let current = std::env::current_exe().map_err(UpdateInstallError::CurrentExecutable)?;
    Ok(registered_install_location_matches(&current))
}

/// Inspect legacy handoff requests before they can change the journal or run Setup.
pub fn reject_automatic_update() -> Result<(), UpdateInstallError> {
    if std::env::args_os()
        .skip(1)
        .any(|arg| arg.eq_ignore_ascii_case("--install-update"))
    {
        return Err(UpdateInstallError::UpdatesUnavailable);
    }
    Ok(())
}

/// Recover abandoned installer state only from the registered installation.
/// A matching marker or validated interrupted handoff still needs a live ready signal.
pub fn prepare_post_install_health()
-> Result<Option<PostInstallHealthCheck>, UpdateInstallError> {
    let _journal_guard = lock_update_journal()?;
    // A live dock-only restart cannot attest to the staged shell. Leave its
    // marker for the first complete sign-in, even for a compatible live pair.
    if std::env::var("LOTUS_SUPERVISOR_VERSION").as_deref() != Ok(env!("CARGO_PKG_VERSION"))
    {
        return Ok(None);
    }
    let expected_version = env!("CARGO_PKG_VERSION").to_owned();
    let pending_marker =
        readiness::verify_marker(&post_install_health_marker()?, &expected_version)
            .map_err(readiness_error)?;

    let mut attempt_id = None;
    if let Some(journal) = read_journal()? {
        validate_journal(&journal)?;
        if journal.target_version == expected_version
            && (matches!(journal.phase, UpdatePhase::RuntimeReady)
                || (pending_marker
                    && matches!(journal.phase, UpdatePhase::InstallerRunning)))
        {
            attempt_id = Some(journal.attempt_id);
        } else {
            cleanup_journal_staging(&journal)?;
            clear_journal()?;
            crate::diagnostics::record_message(
                "update.recovered",
                journal.diagnostic.as_deref().unwrap_or(
                    "Recovered an abandoned update. Use Setup with Lotus stopped to install updates.",
                ),
            );
        }
    }

    Ok(
        (pending_marker || attempt_id.is_some() || rollback::checking()?.is_some())
            .then_some(PostInstallHealthCheck {
                attempt_id,
                expected_version,
            }),
    )
}

pub fn complete_post_install_runtime_readiness(
    health: PostInstallHealthCheck,
) -> Result<(), UpdateInstallError> {
    std::thread::Builder::new()
        .name("lotus-update-readiness".to_owned())
        .spawn(move || {
            if let Err(error) = commit_post_install_runtime_readiness(&health) {
                crate::diagnostics::record_error(
                    "update.runtime_readiness_journal",
                    &error,
                );
                return;
            }
            crate::diagnostics::record_message(
                "update.runtime_readiness",
                "the installed runtime produced a usable frame and made UI progress",
            );
            if let Err(e) = delivery::cleanup::after_health() {
                crate::diagnostics::record_error("update.cleanup", &e);
            }
            for error in cleanup_stale_staging() {
                crate::diagnostics::record_error("update.cleanup_stale", &error);
            }
        })
        .map(|_| ())
        .map_err(UpdateInstallError::RuntimeReadinessThread)
}

fn commit_post_install_runtime_readiness(
    health: &PostInstallHealthCheck,
) -> Result<(), UpdateInstallError> {
    let supervisor = crate::desktop::host::Supervisor::inherited()
        .ok_or(UpdateInstallError::StaleHealthCompletion)?;
    let started = std::time::Instant::now();
    while !supervisor.update_ready() {
        if started.elapsed().as_secs() >= 40 || !supervisor.is_attached() {
            return Err(UpdateInstallError::StaleHealthCompletion);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _journal_guard = lock_update_journal()?;

    if !supervisor.update_ready() || health.expected_version != env!("CARGO_PKG_VERSION") {
        return Err(UpdateInstallError::StaleHealthCompletion);
    }
    let marker = post_install_health_marker()?;
    let recorded = readiness::record_ready(
        &marker,
        &health.expected_version,
        readiness_error,
        || {
            let recorded = record_runtime_ready(health)?;
            rollback::confirm()?;
            Ok(recorded)
        },
    )?;
    if recorded {
        clear_journal()?;
    }
    Ok(())
}

fn record_runtime_ready(
    health: &PostInstallHealthCheck,
) -> Result<bool, UpdateInstallError> {
    let Some(mut journal) = read_journal()? else {
        return if health.attempt_id.is_none() {
            Ok(false)
        } else {
            Err(UpdateInstallError::StaleHealthCompletion)
        };
    };
    validate_journal(&journal)?;
    if journal.target_version != health.expected_version
        || health.attempt_id.as_ref() != Some(&journal.attempt_id)
        || !matches!(
            journal.phase,
            UpdatePhase::InstallerRunning | UpdatePhase::RuntimeReady
        )
    {
        return Err(UpdateInstallError::StaleHealthCompletion);
    }
    journal.phase = UpdatePhase::RuntimeReady;
    journal.diagnostic = None;
    write_journal(&journal)?;
    cleanup_journal_staging(&journal)?;
    Ok(true)
}

fn readiness_error(error: MarkerError) -> UpdateInstallError {
    match error {
        MarkerError::Read(error) => UpdateInstallError::HealthMarkerRead(error),
        MarkerError::Remove(error) => UpdateInstallError::HealthMarkerRemove(error),
        MarkerError::VersionMismatch { .. } => UpdateInstallError::StaleHealthCompletion,
    }
}

pub fn cleanup_stale_staging() -> Vec<UpdateInstallError> {
    let _journal_guard = match lock_update_journal() {
        Ok(guard) => guard,
        Err(error) => return vec![error],
    };
    let journal = match read_journal() {
        Ok(journal) => journal,
        Err(error) => return vec![error],
    };
    let entries = match fs::read_dir(std::env::temp_dir()) {
        Ok(entries) => entries,
        Err(error) => return vec![UpdateInstallError::StaleEnumeration(error)],
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_staging_directory(path))
        .filter(|path| {
            journal
                .as_ref()
                .is_none_or(|journal| !paths_equal(path, &journal.staging_directory))
        })
        .filter(|path| is_stale(path))
        .filter_map(|path| cleanup_staging_directory(&path).err())
        .collect()
}

fn cleanup_staging_directory(path: &Path) -> Result<(), UpdateInstallError> {
    let directory = staging_directory_from_path(path)?;
    remove_staging_directory(directory, |marker| {
        let version = std::str::from_utf8(marker).map_err(std::io::Error::other)?;
        lotus_framework_update::Version::parse(version)
            .map(|_| ())
            .map_err(std::io::Error::other)
    })
}

fn local_app_data() -> Result<PathBuf, UpdateInstallError> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or(UpdateInstallError::MissingLocalAppData)
}

fn journal_path() -> Result<PathBuf, UpdateInstallError> {
    local_app_data().map(|directory| directory.join("Lotus").join(UPDATE_STATE_NAME))
}
fn post_install_health_marker() -> Result<PathBuf, UpdateInstallError> {
    let executable =
        std::env::current_exe().map_err(UpdateInstallError::CurrentExecutable)?;
    executable
        .parent()
        .map(|directory| directory.join(POST_INSTALL_HEALTH_MARKER_NAME))
        .ok_or(UpdateInstallError::InvalidInstallDirectory)
}

fn registered_install_location_matches(executable: &Path) -> bool {
    executable
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("lotus.exe"))
        && installed_root(executable).is_some()
}

fn registered_install_location() -> Option<PathBuf> {
    let key = windows_registry::CURRENT_USER.open(UNINSTALL_KEY).ok()?;
    key.get_string("InstallLocation").ok().map(PathBuf::from)
}

fn read_journal() -> Result<Option<UpdateJournal>, UpdateInstallError> {
    let path = journal_path()?;
    JsonFile::new(&path).read().map_err(|error| match error {
        JsonError::Io(error) => UpdateInstallError::JournalRead(error),
        JsonError::Json(error) => UpdateInstallError::JournalDecode(error),
    })
}
fn write_journal(journal: &UpdateJournal) -> Result<(), UpdateInstallError> {
    let path = journal_path()?;
    JsonFile::new(&path)
        .write(journal, JsonFormat::Compact, WriteMode::Replace)
        .map_err(|error| match error {
            JsonError::Io(error) => UpdateInstallError::JournalWrite(error),
            JsonError::Json(error) => UpdateInstallError::JournalEncode(error),
        })
}
fn clear_journal() -> Result<(), UpdateInstallError> {
    let path = journal_path()?;
    if path.exists() {
        fs::remove_file(path).map_err(UpdateInstallError::JournalRemove)?;
    }
    Ok(())
}
fn validate_journal(journal: &UpdateJournal) -> Result<(), UpdateInstallError> {
    validate_journal_structure(journal)?;
    if !handoff::owners_exited(
        [journal.owner, journal.installer_owner],
        UpdateOwner::is_running,
    )? {
        return Err(UpdateInstallError::JournalBusy);
    }
    Ok(())
}

fn validate_journal_structure(journal: &UpdateJournal) -> Result<(), UpdateInstallError> {
    validate_journal_staging(journal)?;
    if journal
        .source_executable
        .file_name()
        .is_none_or(|name| !name.eq_ignore_ascii_case("lotus.exe"))
    {
        return Err(UpdateInstallError::InvalidSource);
    }
    Ok(())
}

fn validate_journal_staging(journal: &UpdateJournal) -> Result<(), UpdateInstallError> {
    let path = &journal.staging_directory;
    if !has_staging_path_shape(path) {
        return Err(UpdateInstallError::InvalidCleanupPath(path.to_owned()));
    }
    match path.symlink_metadata() {
        Ok(_)
            if staging_marker(path)
                .is_ok_and(|marker| marker == journal.target_version.as_bytes()) =>
        {
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(UpdateInstallError::InvalidCleanupPath(path.to_owned())),
    }
}

fn cleanup_journal_staging(journal: &UpdateJournal) -> Result<(), UpdateInstallError> {
    validate_journal(journal)?;
    remove_staging_directory(&journal.staging_directory, |marker| {
        if marker == journal.target_version.as_bytes() {
            Ok(())
        } else {
            Err(std::io::Error::other("the staged update version changed"))
        }
    })
}

fn remove_staging_directory(
    directory: &Path,
    validate_marker: impl FnOnce(&[u8]) -> std::io::Result<()>,
) -> Result<(), UpdateInstallError> {
    lotus_update::staging_layout(&std::env::temp_dir())
        .map_err(|error| UpdateInstallError::Cleanup(std::io::Error::other(error)))?
        .cleanup(directory, validate_marker)
        .map_err(UpdateInstallError::Cleanup)
}

fn staging_marker(directory: &Path) -> std::io::Result<Vec<u8>> {
    lotus_update::staging_layout(&std::env::temp_dir())
        .map_err(std::io::Error::other)?
        .read_marker(directory)
}

fn lock_update_journal() -> Result<UpdateStateLock, UpdateInstallError> {
    let directory = local_app_data()?.join("Lotus");
    fs::create_dir_all(&directory).map_err(UpdateInstallError::JournalLock)?;
    UpdateStateLock::try_acquire(&directory.join(UPDATE_LOCK_NAME))
        .map_err(UpdateInstallError::JournalLock)?
        .ok_or(UpdateInstallError::JournalBusy)
}

fn staging_directory_from_path(path: &Path) -> Result<&Path, UpdateInstallError> {
    if has_staging_path_shape(path) {
        validate_staging_reference(path)?;
        return Ok(path);
    }
    let Some(parent) = path.parent() else {
        return Err(UpdateInstallError::InvalidCleanupPath(path.to_owned()));
    };
    if path
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("lotus-setup.exe"))
        && has_staging_path_shape(parent)
    {
        validate_staging_reference(parent)?;
        Ok(parent)
    } else {
        Err(UpdateInstallError::InvalidCleanupPath(path.to_owned()))
    }
}
fn is_staging_directory(path: &Path) -> bool {
    has_staging_path_shape(path) && staging_marker(path).is_ok()
}
fn validate_staging_reference(path: &Path) -> Result<(), UpdateInstallError> {
    if has_staging_path_shape(path)
        && (path
            .symlink_metadata()
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
            || staging_marker(path).is_ok())
    {
        Ok(())
    } else {
        Err(UpdateInstallError::InvalidCleanupPath(path.to_owned()))
    }
}
fn has_staging_path_shape(path: &Path) -> bool {
    path.parent()
        .is_some_and(|parent| paths_equal(parent, &std::env::temp_dir()))
        && has_staging_name(path)
}
fn has_staging_name(path: &Path) -> bool {
    path.file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| name.starts_with("lotus-update-"))
}
fn is_stale(path: &Path) -> bool {
    path.metadata()
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age >= STALE_STAGING_AGE)
}
fn paths_equal(left: &Path, right: &Path) -> bool {
    let mut left = left.components();
    let mut right = right.components();

    loop {
        match (left.next(), right.next()) {
            (Some(left), Some(right))
                if left.as_os_str().eq_ignore_ascii_case(right.as_os_str()) => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

#[derive(Debug, Error)]
pub enum UpdateStartError {
    #[error(
        "Automatic updates are unavailable. Run Lotus Setup manually while Lotus is stopped."
    )]
    UpdatesUnavailable,
    #[error("Lotus could not start its update work: {0}")]
    Thread(#[source] std::io::Error),
}
#[derive(Debug, Error)]
pub enum UpdateInstallError {
    #[error("Could not prepare this update: {0}")]
    Delivery(String),
    #[error("LOCALAPPDATA is unavailable")]
    MissingLocalAppData,
    #[error("Lotus could not locate its executable: {0}")]
    CurrentExecutable(#[source] std::io::Error),
    #[error(
        "Automatic updates are unavailable. Run Lotus Setup manually while Lotus is stopped."
    )]
    UpdatesUnavailable,
    #[error("Lotus could not query its update owner: {0}")]
    OwnerQuery(#[source] crate::NativeError),
    #[error(
        "update owner process {process_id} returned an unexpected wait status {status}"
    )]
    OwnerWaitStatus { process_id: u32, status: u32 },
    #[error("the update source executable is invalid")]
    InvalidSource,
    #[error("the Lotus installation directory is invalid")]
    InvalidInstallDirectory,
    #[error("refusing to clean an invalid update path: {0}")]
    InvalidCleanupPath(PathBuf),
    #[error("Lotus could not remove its staged update: {0}")]
    Cleanup(#[source] std::io::Error),
    #[error("Lotus could not enumerate stale update staging: {0}")]
    StaleEnumeration(#[source] std::io::Error),
    #[error("Lotus could not read its update journal: {0}")]
    JournalRead(#[source] std::io::Error),
    #[error("Lotus could not decode its update journal: {0}")]
    JournalDecode(#[source] serde_json::Error),
    #[error("Lotus could not encode its update journal: {0}")]
    JournalEncode(#[source] serde_json::Error),
    #[error("Lotus could not write its update journal: {0}")]
    JournalWrite(#[source] std::io::Error),
    #[error("Lotus could not remove its update journal: {0}")]
    JournalRemove(#[source] std::io::Error),
    #[error("Lotus could not lock its update state: {0}")]
    JournalLock(#[source] std::io::Error),
    #[error("Lotus could not clear its post-install health marker: {0}")]
    HealthMarkerRemove(#[source] std::io::Error),
    #[error("Lotus could not read its post-install health marker: {0}")]
    HealthMarkerRead(#[source] std::io::Error),
    #[error("a stale Lotus process tried to complete another update attempt")]
    StaleHealthCompletion,
    #[error("Lotus is still finishing the previous update attempt")]
    JournalBusy,
    #[error("Lotus could not start its runtime-readiness writer: {0}")]
    RuntimeReadinessThread(#[source] std::io::Error),
}
