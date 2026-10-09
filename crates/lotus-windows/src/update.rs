mod owner;

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use atomic_write_file::AtomicWriteFile;
pub use lotus_core::settings::UpdateChannel;
pub use lotus_update::{Release, StagedUpdate, UpdateError, UpdateResult, UpdateStatus};
use lotus_update::{UpdateStateLock, UpdateWorker};
use owner::{UpdateOwner, capture_owner};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;

use crate::messages::UPDATE_WAKE as UPDATE_WAKE_MESSAGE;
use crate::startup::{parse_startup_args, wait_for_restart_source};

const INSTALL_UPDATE_ARGUMENT: &str = "--install-update";
const UPDATE_HELPER_NAME: &str = "lotus-update-helper.exe";
const UPDATE_STATE_NAME: &str = "update-state.json";
const UPDATE_LOCK_NAME: &str = "update-state.lock";
const STAGING_MARKER_NAME: &str = "lotus-update.staged";
const POST_INSTALL_HEALTH_MARKER_NAME: &str = "lotus-health.pending";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{EB208C8B-11C0-4B22-93A9-8113140647AA}_is1";
const STALE_STAGING_AGE: Duration = Duration::from_hours(24);

pub struct UpdateChecker {
    owner_thread: u32,
    updates_allowed: bool,
    worker: UpdateWorker,
}

impl UpdateChecker {
    pub fn new(updates_allowed: bool) -> Self {
        Self {
            owner_thread: unsafe { GetCurrentThreadId() },
            updates_allowed,
            worker: UpdateWorker::new(),
        }
    }
    pub fn start_check(
        &self,
        current_version: &'static str,
        channel: UpdateChannel,
    ) -> Result<bool, UpdateStartError> {
        if !self.updates_allowed {
            return Err(UpdateStartError::UpdatesUnavailable);
        }
        self.worker
            .start_check(current_version, channel, self.wake())
            .map_err(UpdateStartError::Thread)
    }
    pub fn start_download(&self, release: Release) -> Result<bool, UpdateStartError> {
        if !self.updates_allowed {
            return Err(UpdateStartError::UpdatesUnavailable);
        }
        self.worker
            .start_download(release, self.wake())
            .map_err(UpdateStartError::Thread)
    }
    pub fn drain(&self) -> impl Iterator<Item = UpdateResult> + '_ {
        self.worker.drain()
    }
    fn wake(&self) -> impl FnOnce() + Send + 'static {
        let owner_thread = self.owner_thread;
        move || {
            let _ = unsafe {
                PostThreadMessageW(owner_thread, UPDATE_WAKE_MESSAGE, WPARAM(0), LPARAM(0))
            };
        }
    }
}
impl Default for UpdateChecker {
    fn default() -> Self {
        Self::new(crate::startup::StartupMode::Standard.allows_update_operations())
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
    attempt_id: String,
    expected_version: String,
}

pub fn is_installed() -> Result<bool, UpdateInstallError> {
    let current = std::env::current_exe().map_err(UpdateInstallError::CurrentExecutable)?;
    Ok(installation_identity(&current))
}

pub fn is_installer_managed_executable() -> Result<bool, UpdateInstallError> {
    let current = std::env::current_exe().map_err(UpdateInstallError::CurrentExecutable)?;
    Ok(installation_identity(&current))
}

pub(crate) fn is_installer_managed_path(executable: &Path) -> bool {
    executable.is_file() && installation_identity(executable)
}

pub(crate) fn installer_executable_from_metadata() -> Option<PathBuf> {
    let executable = registered_install_location()?.join("lotus.exe");
    is_installer_managed_path(&executable).then_some(executable)
}

pub fn post_install_health_pending() -> Result<bool, UpdateInstallError> {
    Ok(post_install_health_marker()?.is_file())
}

pub fn interrupted_install_health_pending() -> Result<bool, UpdateInstallError> {
    let _journal_guard = lock_update_journal()?;
    let Some(journal) = read_journal()? else {
        return Ok(false);
    };
    validate_journal(&journal)?;
    if !matches!(
        journal.phase,
        UpdatePhase::InstallerRunning | UpdatePhase::RuntimeReady
    ) {
        return Ok(false);
    }

    let current = std::env::current_exe().map_err(UpdateInstallError::CurrentExecutable)?;
    Ok(!paths_equal(&current, &journal.source_executable) || is_installed()?)
}

pub fn verify_post_install_target() -> Result<(), UpdateInstallError> {
    let _journal_guard = lock_update_journal()?;
    verify_post_install_target_unlocked()
}

fn verify_post_install_target_unlocked() -> Result<(), UpdateInstallError> {
    let Some(journal) = read_journal()? else {
        return Ok(());
    };
    validate_journal(&journal)?;
    if matches!(journal.phase, UpdatePhase::Failed) {
        return Err(UpdateInstallError::FailedJournal);
    }
    if journal.target_version != env!("CARGO_PKG_VERSION") {
        return Err(UpdateInstallError::TargetVersionMismatch {
            expected: journal.target_version,
            actual: env!("CARGO_PKG_VERSION").to_owned(),
        });
    }
    Ok(())
}

pub fn launch_installer(
    staged: &StagedUpdate,
    mode: crate::startup::StartupMode,
) -> Result<(), UpdateInstallError> {
    if !mode.allows_update_operations() {
        return Err(UpdateInstallError::UpdatesUnavailable);
    }
    let _journal_guard = lock_update_journal()?;
    if read_journal()?.is_some() {
        return Err(UpdateInstallError::JournalBusy);
    }
    validate_staging_directory(&staged.directory)?;
    let source = std::env::current_exe().map_err(UpdateInstallError::CurrentExecutable)?;
    let mut journal = UpdateJournal {
        attempt_id: update_attempt_id(&staged.version),
        owner: capture_owner(std::process::id())?,
        installer_owner: None,
        target_version: staged.version.clone(),
        source_executable: source.clone(),
        staging_directory: staged.directory.clone(),
        phase: UpdatePhase::Prepared,
        diagnostic: None,
    };
    write_journal(&journal)?;
    let helper = staged.directory.join(UPDATE_HELPER_NAME);
    if let Err(error) = fs::copy(&source, &helper) {
        abandon_prepared_update(&journal, "Lotus could not stage its update helper.");
        return Err(UpdateInstallError::CopyHelper(error));
    }
    let mut child = match Command::new(&helper)
        .arg(INSTALL_UPDATE_ARGUMENT)
        .arg(&staged.executable)
        .arg("--restart-after")
        .arg(std::process::id().to_string())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            abandon_prepared_update(&journal, "Lotus could not launch its update helper.");
            return Err(UpdateInstallError::LaunchHelper(error));
        }
    };
    let handoff = (|| {
        journal.owner =
            Some(capture_owner(child.id())?.ok_or(UpdateInstallError::JournalBusy)?);
        write_journal(&journal)
    })();
    if let Err(error) = handoff {
        let _ = child.kill();
        let _ = child.wait();
        abandon_prepared_update(&journal, "Lotus could not hand off its update helper.");
        return Err(error);
    }
    Ok(())
}

pub fn run_helper_if_requested() -> Result<bool, UpdateInstallError> {
    let arguments = std::env::args_os().skip(1).collect::<Vec<_>>();
    let Some(installer) = helper_target(&arguments, INSTALL_UPDATE_ARGUMENT)? else {
        return Ok(false);
    };
    let startup =
        parse_startup_args(&arguments).map_err(UpdateInstallError::StartupArguments)?;
    if !startup.mode.allows_update_operations() {
        return Err(UpdateInstallError::UpdatesUnavailable);
    }
    let _journal_guard = lock_helper_update_journal()?;
    let mut journal = read_journal()?.ok_or(UpdateInstallError::MissingJournal)?;
    validate_journal_structure(&journal)?;
    if !journal
        .owner
        .ok_or(UpdateInstallError::UnexpectedHelperOwner)?
        .is_current()?
    {
        return Err(UpdateInstallError::UnexpectedHelperOwner);
    }
    if !matches!(journal.phase, UpdatePhase::Prepared) {
        return Err(UpdateInstallError::UnexpectedHelperPhase);
    }
    let installer = validated_journal_installer(&installer, &journal)?;
    wait_for_update_source(startup.restart_after)?;
    journal.phase = UpdatePhase::InstallerRunning;
    if let Err(error) = write_journal(&journal) {
        let _ = relaunch_source(&journal);
        return Err(error);
    }
    match run_installer(&installer, &mut journal)
        .and_then(|()| relaunch_installed(&journal))
    {
        Ok(()) => Ok(true),
        Err(error) => {
            recover_failed_update(&journal, &error.to_string())?;
            Ok(true)
        }
    }
}

pub fn recover_startup(
    post_install_health: bool,
) -> Result<Option<String>, UpdateInstallError> {
    let _journal_guard = lock_update_journal()?;

    if post_install_health {
        return Ok(None);
    }
    let Some(mut journal) = read_journal()? else {
        return Ok(None);
    };
    validate_journal(&journal)?;
    if matches!(journal.phase, UpdatePhase::RuntimeReady) {
        cleanup_journal_staging(&journal)?;
        clear_journal()?;
        return Ok(None);
    }
    if matches!(journal.phase, UpdatePhase::Failed) {
        return Ok(None);
    }
    journal.phase = UpdatePhase::Failed;
    journal.diagnostic = Some(format!(
        "Lotus did not finish installing version {}. Please re-run the Lotus installer to repair the installation.",
        journal.target_version
    ));
    write_journal(&journal)?;
    cleanup_journal_staging(&journal)?;
    let diagnostic = journal.diagnostic;
    clear_journal()?;
    Ok(diagnostic)
}

pub fn recover_failed_update_notice(
    mode: crate::startup::StartupMode,
) -> Result<Option<String>, UpdateInstallError> {
    let _journal_guard = lock_update_journal()?;

    if !mode.allows_update_operations() {
        return Ok(None);
    }
    let Some(journal) = read_journal()? else {
        return Ok(None);
    };
    validate_journal(&journal)?;
    if !matches!(journal.phase, UpdatePhase::Failed) {
        return Ok(None);
    }

    let current = std::env::current_exe().map_err(UpdateInstallError::CurrentExecutable)?;
    if !paths_equal(&current, &journal.source_executable) {
        return Ok(None);
    }

    cleanup_journal_staging(&journal)?;
    let diagnostic = journal.diagnostic;
    clear_journal()?;
    Ok(diagnostic)
}

pub fn prepare_post_install_health() -> Result<PostInstallHealthCheck, UpdateInstallError> {
    let _journal_guard = lock_update_journal()?;
    verify_post_install_target_unlocked()?;
    let expected_version = env!("CARGO_PKG_VERSION").to_owned();
    let marker = post_install_health_marker()?;
    if marker.exists() {
        let marker_version =
            fs::read_to_string(&marker).map_err(UpdateInstallError::HealthMarkerRead)?;
        let marker_version = marker_version.trim();
        if marker_version != expected_version {
            return Err(UpdateInstallError::TargetVersionMismatch {
                expected: marker_version.to_owned(),
                actual: expected_version,
            });
        }
    }
    let attempt_id = read_journal()?
        .map(|journal| journal.attempt_id)
        .unwrap_or_default();
    Ok(PostInstallHealthCheck {
        attempt_id,
        expected_version,
    })
}

pub fn fail_post_install_health(diagnostic: &str) -> Result<(), UpdateInstallError> {
    let _journal_guard = lock_update_journal()?;
    verify_post_install_target_unlocked()?;

    if let Some(mut journal) = read_journal()? {
        validate_journal(&journal)?;
        journal.phase = UpdatePhase::Failed;
        journal.diagnostic = Some(diagnostic.to_owned());
        write_journal(&journal)?;
    }
    Ok(())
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
    let _journal_guard = lock_update_journal()?;

    if health.expected_version != env!("CARGO_PKG_VERSION") {
        return Err(UpdateInstallError::StaleHealthCompletion);
    }
    if let Some(mut journal) = read_journal()? {
        validate_journal(&journal)?;
        if journal.target_version != health.expected_version
            || journal.attempt_id != health.attempt_id
        {
            return Err(UpdateInstallError::StaleHealthCompletion);
        }
        let installed =
            std::env::current_exe().map_err(UpdateInstallError::CurrentExecutable)?;
        if !paths_equal(&journal.source_executable, &installed) {
            crate::diagnostics::record_message(
                "update.portable_migration",
                &format!(
                    "Lotus installed version {} while preserving settings from {}.",
                    journal.target_version,
                    journal.source_executable.display()
                ),
            );
        }
        journal.phase = UpdatePhase::RuntimeReady;
        journal.diagnostic = None;
        write_journal(&journal)?;
        cleanup_journal_staging(&journal)?;
        clear_journal()?;
    } else if !health.attempt_id.is_empty() {
        return Err(UpdateInstallError::StaleHealthCompletion);
    }
    let marker = post_install_health_marker()?;
    if marker.exists() {
        let marker_version =
            fs::read_to_string(&marker).map_err(UpdateInstallError::HealthMarkerRead)?;
        if marker_version.trim() != health.expected_version {
            return Err(UpdateInstallError::StaleHealthCompletion);
        }
        fs::remove_file(marker).map_err(UpdateInstallError::HealthMarkerRemove)?;
    }
    Ok(())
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

pub fn cleanup_requested_staging_directory(path: &Path) -> Result<(), UpdateInstallError> {
    let _journal_guard = lock_update_journal()?;

    let journal = read_journal()?.ok_or(UpdateInstallError::MissingJournal)?;
    validate_journal(&journal)?;
    let directory = named_staging_directory_from_path(path)?;
    if !paths_equal(directory, &journal.staging_directory) {
        return Err(UpdateInstallError::InvalidCleanupPath(path.to_owned()));
    }
    cleanup_journal_staging(&journal)
}

fn cleanup_staging_directory(path: &Path) -> Result<(), UpdateInstallError> {
    let directory = staging_directory_from_path(path)?;
    remove_staging_directory(directory)
}
pub const fn is_update_wake(message: u32) -> bool {
    message == UPDATE_WAKE_MESSAGE
}

fn run_installer(
    installer: &Path,
    journal: &mut UpdateJournal,
) -> Result<(), UpdateInstallError> {
    let mut child = Command::new(installer)
        .arg("/VERYSILENT")
        .arg("/SUPPRESSMSGBOXES")
        .arg("/NORESTART")
        .arg("/RESTARTLOTUS=0")
        .spawn()
        .map_err(UpdateInstallError::LaunchInstaller)?;
    let ownership = (|| {
        journal.installer_owner = capture_owner(child.id())?;
        write_journal(journal)
    })();
    // Even if recording ownership fails, the installer must finish before recovery.
    let status = child.wait().map_err(UpdateInstallError::WaitInstaller)?;
    ownership?;
    if status.success() {
        Ok(())
    } else {
        Err(UpdateInstallError::InstallerExit(status.code()))
    }
}
fn recover_failed_update(
    journal: &UpdateJournal,
    detail: &str,
) -> Result<(), UpdateInstallError> {
    let diagnostic = format!(
        "Lotus could not install version {}. The installer failed: {detail} Please re-run the Lotus installer to repair the installation.",
        journal.target_version
    );
    let journal_result = fail_journal(journal, &diagnostic);
    relaunch_source(journal)?;
    journal_result
}
fn relaunch_source(journal: &UpdateJournal) -> Result<(), UpdateInstallError> {
    restart_command(
        &journal.source_executable,
        &journal.staging_directory,
        false,
    )
    .spawn()
    .map_err(UpdateInstallError::LaunchSource)?;
    Ok(())
}
fn relaunch_installed(journal: &UpdateJournal) -> Result<(), UpdateInstallError> {
    let executable = installer_executable_from_metadata()
        .ok_or(UpdateInstallError::InvalidInstallDirectory)?;
    restart_command(&executable, &journal.staging_directory, true)
        .spawn()
        .map_err(UpdateInstallError::LaunchInstalled)?;
    Ok(())
}
fn restart_command(
    executable: &Path,
    staging_directory: &Path,
    post_install_health: bool,
) -> Command {
    let mut command = Command::new(executable);
    // The helper owns a running executable inside staging until this process exits.
    command
        .arg("--restart-after")
        .arg(std::process::id().to_string())
        .arg("--cleanup-update")
        .arg(staging_directory)
        .arg("--open-settings");
    if post_install_health {
        command.arg("--post-install-health");
    }
    command
}
fn abandon_prepared_update(journal: &UpdateJournal, diagnostic: &str) {
    if let Err(error) = fail_journal(journal, diagnostic) {
        crate::diagnostics::record_error("update.rollback_journal", &error);
        return;
    }
    if let Err(error) = cleanup_staging_directory(&journal.staging_directory) {
        crate::diagnostics::record_error("update.rollback_cleanup", &error);
        return;
    }
    if let Err(error) = clear_journal() {
        crate::diagnostics::record_error("update.rollback_journal", &error);
    }
}
fn fail_journal(
    journal: &UpdateJournal,
    diagnostic: &str,
) -> Result<(), UpdateInstallError> {
    let mut failed = journal.clone();
    failed.phase = UpdatePhase::Failed;
    failed.owner = None;
    failed.diagnostic = Some(diagnostic.to_owned());
    write_journal(&failed)
}
fn wait_for_update_source(restart_after: Option<u32>) -> Result<(), UpdateInstallError> {
    wait_for_restart_source(restart_after)
        .map(|_| ())
        .map_err(UpdateInstallError::RestartWait)
}
fn helper_target(
    arguments: &[OsString],
    argument_name: &str,
) -> Result<Option<PathBuf>, UpdateInstallError> {
    let Some(index) = arguments
        .iter()
        .position(|argument| argument_eq(argument, argument_name))
    else {
        return Ok(None);
    };
    arguments
        .get(index + 1)
        .map(PathBuf::from)
        .map(Some)
        .ok_or(UpdateInstallError::MissingTarget)
}
fn local_app_data() -> Result<PathBuf, UpdateInstallError> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or(UpdateInstallError::MissingLocalAppData)
}

fn update_attempt_id(version: &str) -> String {
    let created = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{version}-{}-{created}", std::process::id())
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

fn installation_identity(executable: &Path) -> bool {
    executable
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("lotus.exe"))
        && (registered_install_location_matches(executable)
            || executable.parent().is_some_and(|directory| {
                directory.join("unins000.exe").is_file()
                    || has_pending_install_marker(directory)
            }))
}

fn registered_install_location_matches(executable: &Path) -> bool {
    registered_install_location()
        .is_some_and(|location| paths_equal(executable, &location.join("lotus.exe")))
}

fn registered_install_location() -> Option<PathBuf> {
    let key = windows_registry::CURRENT_USER.open(UNINSTALL_KEY).ok()?;
    key.get_string("InstallLocation").ok().map(PathBuf::from)
}

fn has_pending_install_marker(directory: &Path) -> bool {
    fs::read_to_string(directory.join(POST_INSTALL_HEALTH_MARKER_NAME))
        .is_ok_and(|version| version.trim() == env!("CARGO_PKG_VERSION"))
}
fn read_journal() -> Result<Option<UpdateJournal>, UpdateInstallError> {
    let path = journal_path()?;
    if !path.exists() {
        return Ok(None);
    }
    let content = fs::read(path).map_err(UpdateInstallError::JournalRead)?;
    serde_json::from_slice(&content)
        .map(Some)
        .map_err(UpdateInstallError::JournalDecode)
}
fn write_journal(journal: &UpdateJournal) -> Result<(), UpdateInstallError> {
    let path = journal_path()?;
    let directory = path
        .parent()
        .ok_or(UpdateInstallError::InvalidJournalPath)?;
    fs::create_dir_all(directory).map_err(UpdateInstallError::JournalWrite)?;
    let content = serde_json::to_vec(journal).map_err(UpdateInstallError::JournalEncode)?;
    let mut file = AtomicWriteFile::open(path).map_err(UpdateInstallError::JournalWrite)?;
    file.write_all(&content)
        .map_err(UpdateInstallError::JournalWrite)?;
    file.commit().map_err(UpdateInstallError::JournalWrite)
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
    if let Some(owner) = journal.owner {
        owner.ensure_exited()?;
    }
    if let Some(owner) = journal.installer_owner {
        owner.ensure_exited()?;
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
    if !path.is_absolute() || !has_staging_name(path) {
        return Err(UpdateInstallError::InvalidCleanupPath(path.to_owned()));
    }
    if !path.exists() {
        return Ok(());
    }
    let marker = fs::read_to_string(path.join(STAGING_MARKER_NAME))
        .map_err(|_| UpdateInstallError::InvalidCleanupPath(path.to_owned()))?;
    if marker == journal.target_version {
        Ok(())
    } else {
        Err(UpdateInstallError::InvalidCleanupPath(path.to_owned()))
    }
}

fn validated_journal_installer(
    requested: &Path,
    journal: &UpdateJournal,
) -> Result<PathBuf, UpdateInstallError> {
    let expected = journal.staging_directory.join("lotus-setup.exe");
    let expected = canonicalize_installer_path(expected)?;
    let requested = canonicalize_installer_path(requested.to_owned())?;
    if paths_equal(&requested, &expected) {
        Ok(expected)
    } else {
        Err(UpdateInstallError::InstallerPathMismatch {
            requested,
            expected,
        })
    }
}

fn canonicalize_installer_path(path: PathBuf) -> Result<PathBuf, UpdateInstallError> {
    path.canonicalize()
        .map_err(|source| UpdateInstallError::InstallerPathCanonicalize { path, source })
}

fn cleanup_journal_staging(journal: &UpdateJournal) -> Result<(), UpdateInstallError> {
    validate_journal(journal)?;
    remove_staging_directory(&journal.staging_directory)
}

fn remove_staging_directory(directory: &Path) -> Result<(), UpdateInstallError> {
    if directory.exists() {
        fs::remove_dir_all(directory).map_err(UpdateInstallError::Cleanup)?;
    }
    Ok(())
}

fn lock_update_journal() -> Result<UpdateStateLock, UpdateInstallError> {
    let directory = local_app_data()?.join("Lotus");
    fs::create_dir_all(&directory).map_err(UpdateInstallError::JournalLock)?;
    UpdateStateLock::try_acquire(&directory.join(UPDATE_LOCK_NAME))
        .map_err(UpdateInstallError::JournalLock)?
        .ok_or(UpdateInstallError::JournalBusy)
}

fn lock_helper_update_journal() -> Result<UpdateStateLock, UpdateInstallError> {
    // The launching runtime still holds the lock briefly after spawning us.
    // Only the helper waits; startup and UI operations always return immediately.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match lock_update_journal() {
            Err(UpdateInstallError::JournalBusy) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            result => return result,
        }
    }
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
fn named_staging_directory_from_path(path: &Path) -> Result<&Path, UpdateInstallError> {
    if has_staging_name(path) {
        return Ok(path);
    }
    let Some(parent) = path.parent() else {
        return Err(UpdateInstallError::InvalidCleanupPath(path.to_owned()));
    };
    if path
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("lotus-setup.exe"))
        && has_staging_name(parent)
    {
        Ok(parent)
    } else {
        Err(UpdateInstallError::InvalidCleanupPath(path.to_owned()))
    }
}
fn validate_staging_directory(path: &Path) -> Result<(), UpdateInstallError> {
    if is_staging_directory(path) {
        Ok(())
    } else {
        Err(UpdateInstallError::InvalidCleanupPath(path.to_owned()))
    }
}
fn is_staging_directory(path: &Path) -> bool {
    has_staging_path_shape(path) && path.join(STAGING_MARKER_NAME).is_file()
}
fn validate_staging_reference(path: &Path) -> Result<(), UpdateInstallError> {
    if has_staging_path_shape(path)
        && (!path.exists() || path.join(STAGING_MARKER_NAME).is_file())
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
fn argument_eq(argument: &OsStr, expected: &str) -> bool {
    argument
        .to_str()
        .is_some_and(|argument| argument.eq_ignore_ascii_case(expected))
}

#[derive(Debug, Error)]
pub enum UpdateStartError {
    #[error("updates require an installed release build")]
    UpdatesUnavailable,
    #[error("Lotus could not start its update work: {0}")]
    Thread(#[source] std::io::Error),
}
#[derive(Debug, Error)]
pub enum UpdateInstallError {
    #[error("LOCALAPPDATA is unavailable")]
    MissingLocalAppData,
    #[error("Lotus could not locate its executable: {0}")]
    CurrentExecutable(#[source] std::io::Error),
    #[error("the update helper is missing its installer target")]
    MissingTarget,
    #[error("updates require an installed release build")]
    UpdatesUnavailable,
    #[error("the update journal is unavailable")]
    MissingJournal,
    #[error("the update journal records a failed installation")]
    FailedJournal,
    #[error("the update helper requires a prepared update journal")]
    UnexpectedHelperPhase,
    #[error("the update helper does not own the prepared update attempt")]
    UnexpectedHelperOwner,
    #[error("Lotus could not query its update owner: {0}")]
    OwnerQuery(#[source] crate::NativeError),
    #[error(
        "update owner process {process_id} returned an unexpected wait status {status}"
    )]
    OwnerWaitStatus { process_id: u32, status: u32 },
    #[error("the update installed Lotus {actual}, but expected Lotus {expected}")]
    TargetVersionMismatch { expected: String, actual: String },
    #[error("the update source executable is invalid")]
    InvalidSource,
    #[error("the update journal path is invalid")]
    InvalidJournalPath,
    #[error("the Lotus installation directory is invalid")]
    InvalidInstallDirectory,
    #[error("invalid update helper arguments: {0}")]
    StartupArguments(#[source] crate::startup::StartupArgsError),
    #[error("the update helper could not wait for Lotus: {0}")]
    RestartWait(#[source] crate::startup::RestartWaitError),
    #[error("Lotus could not stage its update helper: {0}")]
    CopyHelper(#[source] std::io::Error),
    #[error("Lotus could not launch its update helper: {0}")]
    LaunchHelper(#[source] std::io::Error),
    #[error("Lotus could not launch its installer: {0}")]
    LaunchInstaller(#[source] std::io::Error),
    #[error("Lotus could not wait for its installer: {0}")]
    WaitInstaller(#[source] std::io::Error),
    #[error("the update helper installer target could not be resolved ({path}): {source}")]
    InstallerPathCanonicalize {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(
        "the update helper installer target does not match the prepared update ({requested} instead of {expected})"
    )]
    InstallerPathMismatch {
        requested: PathBuf,
        expected: PathBuf,
    },
    #[error("the Lotus installer exited unsuccessfully ({0:?})")]
    InstallerExit(Option<i32>),
    #[error("Lotus could not relaunch its pre-update executable: {0}")]
    LaunchSource(#[source] std::io::Error),
    #[error("Lotus could not launch its installed executable: {0}")]
    LaunchInstalled(#[source] std::io::Error),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_rejects_a_live_installer_after_helper_exit() {
        let mut journal = UpdateJournal {
            attempt_id: update_attempt_id("test"),
            owner: None,
            installer_owner: capture_owner(std::process::id()).unwrap(),
            target_version: "test".to_owned(),
            source_executable: PathBuf::from("lotus.exe"),
            staging_directory: std::env::temp_dir().join(format!(
                "lotus-update-{}",
                update_attempt_id("ownership-test"),
            )),
            phase: UpdatePhase::InstallerRunning,
            diagnostic: None,
        };
        assert!(matches!(
            validate_journal(&journal),
            Err(UpdateInstallError::JournalBusy)
        ));
        journal.installer_owner = None;
        validate_journal(&journal).unwrap();
    }

    #[test]
    fn installed_restart_waits_for_helper_before_cleanup_and_health() {
        let executable = Path::new("installed/lotus.exe");
        let staging = Path::new("temporary/lotus-update-1");
        let command = restart_command(executable, staging, true);
        assert_eq!(command.get_program(), executable.as_os_str());
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                OsStr::new("--restart-after"),
                OsStr::new(&std::process::id().to_string()),
                OsStr::new("--cleanup-update"),
                staging.as_os_str(),
                OsStr::new("--open-settings"),
                OsStr::new("--post-install-health"),
            ],
        );
    }

    #[test]
    fn failed_restart_preserves_source_and_omits_install_health() {
        let executable = Path::new("portable/lotus.exe");
        let staging = Path::new("temporary/lotus-update-1");
        let command = restart_command(executable, staging, false);
        assert_eq!(command.get_program(), executable.as_os_str());
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                OsStr::new("--restart-after"),
                OsStr::new(&std::process::id().to_string()),
                OsStr::new("--cleanup-update"),
                staging.as_os_str(),
                OsStr::new("--open-settings"),
            ],
        );
    }
}
