//! Setup stages a complete version beside the live binaries. Only an atomic
//! receipt selects it. The policy and permission files always name the fixed
//! launcher, never a version directory.
pub(super) mod bundle;
pub(super) mod cleanup;
mod trial;
pub use trial::LiveTrial;
mod installed;
pub(crate) mod rollback;
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use lotus_framework_storage::{JsonFile, JsonFormat, WriteMode};
use serde::{Deserialize, Serialize};

use super::{
    InstallTiming, StagedUpdate, UpdateInstallError as Error, paths_equal,
    registered_install_location,
};
use crate::desktop::host;

const RECEIPT: &str = "lotus-release.json";
const SHELL: &str = "lotus-shell.exe";
const DOCK: &str = "lotus.exe";

#[derive(Deserialize, Serialize)]
struct Selection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generation: Option<String>,
    version: String,
    restart_dock: bool,
    previous_dock: Option<String>,
    // New fields are optional so existing receipts and the fixed bootstrap
    // remain usable across upgrades.
    #[serde(default)]
    settings_for_dock: Option<String>,
    #[serde(default)]
    shell_pending: Option<bool>,
}

fn payload(root: &Path, version: &str) -> Result<PathBuf, Error> {
    let parsed = semver::Version::parse(version).map_err(|_| Error::InvalidSource)?;
    if parsed.to_string() != version || version.len() > 96 {
        return Err(Error::InvalidSource);
    }
    let path = root.join("releases").join(version);
    rollback::plain(root)?;
    rollback::plain(&root.join("releases"))?;
    rollback::plain(&path)?;
    if ![SHELL, DOCK, "lotus-settings.exe"].iter().all(|file| {
        rollback::plain(&path.join(file)).unwrap_or(false) && path.join(file).is_file()
    }) {
        return Err(Error::InvalidInstallDirectory);
    }
    Ok(path)
}

fn setup_root() -> Option<PathBuf> {
    let root = registered_install_location()?;
    let expected = crate::system::folders::known_folder(
        &windows::Win32::UI::Shell::FOLDERID_LocalAppData,
    )?
    .join(r"Programs\Lotus");
    if !paths_equal(&root, &expected) || !root.join("unins000.exe").is_file() {
        return None;
    }
    Some(root)
}

pub fn installed_root(exe: &Path) -> Option<PathBuf> {
    let root = setup_root()?;
    let dir = exe.parent()?;
    (paths_equal(dir, &root)
        || paths_equal(dir, &root.join("releases").join(env!("CARGO_PKG_VERSION"))))
    .then_some(root)
}

fn selection(root: &Path) -> Result<Option<Selection>, Error> {
    rollback::plain(&root.join(RECEIPT))?;
    JsonFile::new(&root.join(RECEIPT))
        .with_limit(4096)
        .read()
        .map_err(|e| Error::Delivery(e.to_string()))
}

/// A different sign-in payload is launched only by the fixed bootstrap.
pub fn boot_payload(exe: &Path) -> Result<Option<PathBuf>, Error> {
    let Some(root) = installed_root(exe) else {
        return Ok(None);
    };
    if !paths_equal(exe, &root.join(SHELL)) {
        return Ok(None);
    }
    selection(&root)?
        .map(|s| payload(&root, &s.version).map(|p| p.join(SHELL)))
        .transpose()
}

pub fn dock_payload(default: &Path) -> Result<PathBuf, Error> {
    if let Some(root) = installed_root(default)
        && let Some(s) = selection(&root)?
        && let Some(version) = s.live_dock(env!("CARGO_PKG_VERSION"))
    {
        return Ok(payload(&root, version)?.join(DOCK));
    }
    Ok(default.to_owned())
}

fn installed_selection() -> Option<Selection> {
    let exe = env::current_exe().ok()?;
    let root = installed_root(&exe)?;
    selection(&root).ok().flatten()
}

pub fn installed_version() -> String {
    installed_selection()
        .map_or_else(|| env!("CARGO_PKG_VERSION").to_owned(), |s| s.version)
}

pub fn pending_sign_in() -> bool {
    installed_selection().is_some_and(|s| {
        let running = env::var("LOTUS_SUPERVISOR_VERSION").ok();
        s.pending(running.as_deref(), env!("CARGO_PKG_VERSION"))
    })
}

impl Selection {
    // None means the supervisor's own dock. A queued sign-in alone cannot
    // authorize a live restart into the selected release.
    fn live_dock(&self, supervisor: &str) -> Option<&str> {
        if self.restart_dock || supervisor == self.version {
            Some(&self.version)
        } else {
            self.previous_dock.as_deref()
        }
    }

    fn pending(&self, supervisor: Option<&str>, dock: &str) -> bool {
        if supervisor == Some(self.version.as_str()) {
            return false;
        }
        (self.restart_dock && self.version != dock)
            || self.shell_pending.unwrap_or(self.version != dock)
    }

    fn for_update(
        version: String,
        timing: InstallTiming,
        previous_dock: Option<String>,
    ) -> Self {
        let restart_dock = matches!(
            timing,
            InstallTiming::RestartDock | InstallTiming::RestartDockAndSignIn
        );
        let settings_for_dock = matches!(
            timing,
            InstallTiming::Settings | InstallTiming::SettingsAndSignIn
        )
        .then(|| env!("CARGO_PKG_VERSION").to_owned());
        Self {
            generation: None,
            version,
            restart_dock,
            previous_dock,
            settings_for_dock,
            shell_pending: Some(!matches!(
                timing,
                InstallTiming::RestartDock | InstallTiming::Settings
            )),
        }
    }
}

/// Reopen Settings from a newer release only for the exact dock it was approved for.
/// If the staged files disappear, keep the original Settings window usable.
pub fn settings_payload(default: &Path) -> PathBuf {
    if let Some(root) = installed_root(default)
        && let Ok(Some(s)) = selection(&root)
        && s.settings_for_dock.as_deref() == Some(env!("CARGO_PKG_VERSION"))
        && let Ok(dir) = payload(&root, &s.version)
    {
        return dir.join("lotus-settings.exe");
    }
    default.to_owned()
}

pub fn start_install(update: &StagedUpdate) -> Result<(), Error> {
    let exe = env::current_exe().map_err(Error::CurrentExecutable)?;
    let root = installed_root(&exe).ok_or(Error::InvalidInstallDirectory)?;
    if !super::is_installed()?
        || !host::Supervisor::inherited().is_some_and(|s| s.active_sign_in())
        || !host::selected_by_policy(&root.join(SHELL))
    {
        return Err(Error::UpdatesUnavailable);
    }
    let activation = trial::available(&root)?;
    let journal = super::lock_update_journal()?;
    let version = &update.version;
    installed::check_target(&root, version)?;
    installed::require_newer(version, env!("CARGO_PKG_VERSION"))?;
    if let Some(info) = &update.package {
        info.validate(version).map_err(bundle::error)?;
        drop(journal);
        bundle::prepare(&root, info, &update.executable)?;
        let lock = super::lock_update_journal()?;
        let supervisor = host::Supervisor::inherited()
            .filter(host::Supervisor::active_sign_in)
            .ok_or(Error::UpdatesUnavailable)?;
        installed::check_target(&root, version)?;
        let timing = bundle::running_plan(&root, &exe, info, host::supports_trials())?;
        if timing != update.timing
            || host::ending_session()
            || !host::selected_by_policy(&root.join(SHELL))
        {
            return Err(Error::UpdatesUnavailable);
        }
        if matches!(
            timing,
            InstallTiming::RestartDock | InstallTiming::RestartDockAndSignIn
        ) {
            trial::propose(&root, info.clone())?;
            drop(lock);
            drop(activation);
            return trial::dispatch(&root, &supervisor);
        }
        return publish(
            &root,
            Selection::for_update(
                version.clone(),
                timing,
                (!paths_equal(&exe, &root.join(DOCK)))
                    .then(|| env!("CARGO_PKG_VERSION").to_owned()),
            ),
        );
    }
    let installer = lotus_update::verify_staged_installer(
        &update.directory,
        &update.version,
        &update.installer_digest(),
    )
    .map_err(|e| Error::Delivery(e.to_string()))?;
    let status = Command::new(installer)
        .args(["/VERYSILENT", "/NORESTART", "/SUPPRESSMSGBOXES", "/SP-"])
        .arg(format!("/LOTUSUPDATE={version}"))
        .status()
        .map_err(|e| Error::Delivery(e.to_string()))?;
    if !status.success() {
        return Err(Error::Delivery(format!("Setup exited with {status}")));
    }
    let dir = payload(&root, version)?;
    let manifest =
        lotus_update::package::Manifest::load(&dir, version).map_err(bundle::error)?;
    bundle::verify(&dir, &manifest)?;
    publish(
        &root,
        Selection::for_update(
            update.version.clone(),
            update.timing,
            (!paths_equal(&exe, &root.join(DOCK)))
                .then(|| env!("CARGO_PKG_VERSION").to_owned()),
        ),
    )
}

/// Setup runs the extracted shell before changing files or uninstall metadata.
/// Silent Setup's caller already owns the journal, so this check is read-only.
pub fn check_installed_update() -> Result<(), Error> {
    let root = setup_root().ok_or(Error::InvalidInstallDirectory)?;
    installed::check_target(&root, env!("CARGO_PKG_VERSION"))?;
    Ok(())
}

/// Interactive Setup runs this from the new version directory. Silent Setup
/// leaves publication to the calling dock, which already holds the lease.
pub fn stage_installed_update() -> Result<(), Error> {
    let _lease = super::lock_update_journal()?;
    let exe = env::current_exe().map_err(Error::CurrentExecutable)?;
    let root = installed_root(&exe).ok_or(Error::InvalidInstallDirectory)?;
    let version = env!("CARGO_PKG_VERSION");
    if !paths_equal(&exe, &payload(&root, version)?.join(SHELL))
        || !host::selected_by_policy(&root.join(SHELL))
    {
        return Err(Error::UpdatesUnavailable);
    }
    let _activation = trial::available(&root)?;
    let previous = installed::check_target(&root, version)?;
    let dir = payload(&root, version)?;
    let manifest =
        lotus_update::package::Manifest::load(&dir, version).map_err(bundle::error)?;
    bundle::verify(&dir, &manifest)?;
    // During startup or shutdown the host can be absent while the supervisor
    // still owns the desktop. Only a free lease proves inactivity.
    let idle = crate::system::single_instance::SingleInstance::acquire_shell_lease()
        .map_err(|e| Error::Delivery(e.to_string()))?;
    let previous_dock = if idle.is_some() {
        None
    } else {
        let active = installed::supervisor_version(&root)?;
        installed::require_newer(version, &active)?;
        previous
            .as_ref()
            .and_then(|s| s.live_dock(&active))
            .map(str::to_owned)
    };
    publish(
        &root,
        Selection::for_update(version.to_owned(), InstallTiming::NextSignIn, previous_dock),
    )
}

fn publish(root: &Path, next: Selection) -> Result<(), Error> {
    let dir = payload(root, &next.version)?;
    if std::fs::read(dir.join(super::POST_INSTALL_HEALTH_MARKER_NAME))
        .ok()
        .as_deref()
        != Some(next.version.as_bytes())
    {
        return Err(Error::InvalidSource);
    }
    rollback::publish(root, next)
}

fn write_selection(root: &Path, next: &Selection) -> Result<(), Error> {
    JsonFile::new(&root.join(RECEIPT))
        .write(next, JsonFormat::Compact, WriteMode::Replace)
        .map_err(|e| Error::Delivery(e.to_string()))
}
