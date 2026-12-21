//! Setup stages a complete version beside the live binaries. Only an atomic
//! receipt selects it. The policy and permission files always name the fixed
//! launcher, never a version directory.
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
    if ![SHELL, DOCK, "lotus-settings.exe"]
        .iter()
        .all(|file| path.join(file).is_file())
    {
        return Err(Error::InvalidInstallDirectory);
    }
    Ok(path)
}

pub fn installed_root(exe: &Path) -> Option<PathBuf> {
    let root = registered_install_location()?;
    let expected = crate::system::folders::known_folder(
        &windows::Win32::UI::Shell::FOLDERID_LocalAppData,
    )?
    .join(r"Programs\Lotus");
    if !paths_equal(&root, &expected) || !root.join("unins000.exe").is_file() {
        return None;
    }
    let dir = exe.parent()?;
    (paths_equal(dir, &root)
        || paths_equal(dir, &root.join("releases").join(env!("CARGO_PKG_VERSION"))))
    .then_some(root)
}

fn selection(root: &Path) -> Result<Option<Selection>, Error> {
    JsonFile::new(&root.join(RECEIPT))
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
    {
        if s.restart_dock || s.version == env!("CARGO_PKG_VERSION") {
            return Ok(payload(&root, &s.version)?.join(DOCK));
        }
        // A queued full release must not undo an earlier dock-only update on restart.
        if let Some(previous) = s.previous_dock {
            return Ok(payload(&root, &previous)?.join(DOCK));
        }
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
    let _lease = super::lock_update_journal()?;
    let exe = env::current_exe().map_err(Error::CurrentExecutable)?;
    let root = installed_root(&exe).ok_or(Error::InvalidInstallDirectory)?;
    if !super::is_installed()?
        || !host::Supervisor::inherited().is_some_and(|s| s.active_sign_in())
        || !host::selected_by_policy(&root.join(SHELL))
    {
        return Err(Error::UpdatesUnavailable);
    }
    let version =
        semver::Version::parse(&update.version).map_err(|_| Error::InvalidSource)?;
    if version
        <= semver::Version::parse(env!("CARGO_PKG_VERSION"))
            .map_err(|_| Error::InvalidSource)?
    {
        return Err(Error::InvalidSource);
    }
    // A manual Setup or another session may have staged a newer release
    // between the offer and acquiring the journal lock.
    if let Some(selected) = selection(&root)?
        && version
            <= semver::Version::parse(&selected.version)
                .map_err(|_| Error::InvalidSource)?
    {
        return Err(Error::UpdatesUnavailable);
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
    let previous = selection(&root)?;
    if let Some(old) = &previous {
        payload(&root, &old.version)?;
        let parse = |s: &str| semver::Version::parse(s).map_err(|_| Error::InvalidSource);
        if parse(&old.version)? >= parse(version)? {
            return Err(Error::InvalidSource);
        }
    }
    publish(
        &root,
        Selection {
            generation: None,
            version: version.to_owned(),
            restart_dock: false,
            previous_dock: previous.map(|s| s.version),
            settings_for_dock: None,
            shell_pending: Some(true),
        },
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
