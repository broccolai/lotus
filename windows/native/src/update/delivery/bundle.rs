//! Verify the complete version before exposing its name. The running desktop is
//! never modified during download, decompression or compatibility checks.
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use lotus_update::package::{FILES, MANIFEST, Manifest, Running};

use super::{
    DOCK, Error, InstallTiming, SHELL, installed, installed_root, paths_equal, payload,
    rollback, selection,
};
use crate::applications::window_tracker::process_image_path;
use crate::desktop::host;

pub(super) fn error(e: impl std::fmt::Display) -> Error {
    Error::Delivery(e.to_string())
}

fn component(root: &Path, image: &Path, name: &str) -> Result<Manifest, Error> {
    let version = installed::product_version(image)?;
    let dir = if paths_equal(image, &root.join(name)) {
        root.to_owned()
    } else {
        payload(root, &version)?
    };
    if !paths_equal(image, &dir.join(name)) {
        return Err(Error::InvalidSource);
    }
    Manifest::load(&dir, &version).map_err(error)
}

pub(super) fn running_plan(
    root: &Path,
    dock: &Path,
    target: &Manifest,
    trials: bool,
) -> Result<InstallTiming, Error> {
    let pid = host::supervisor_pid().ok_or(Error::UpdatesUnavailable)?;
    let supervisor = process_image_path(pid).ok_or(Error::InvalidSource)?;
    let h = component(root, &supervisor, SHELL)?;
    let d = component(root, dock, DOCK)?;
    let route = selection(root)?;
    let editor = if let Some(s) =
        route.filter(|s| s.settings_for_dock.as_deref() == Some(&d.version))
    {
        Manifest::load(&payload(root, &s.version)?, &s.version)
            .map_err(error)?
            .components
    } else {
        d.components.clone()
    };
    if host::supervisor_pid() != Some(pid) {
        return Err(Error::UpdatesUnavailable);
    }
    Ok(Running {
        host: &h.components,
        dock: &d.components,
        settings: &editor,
        trials,
    }
    .plan(&target.components))
}

pub(crate) fn plan_offer(release: &mut lotus_update::Release) {
    let Some(manifest) = &release.package else {
        return;
    };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(root) = installed_root(&exe) else {
        return;
    };
    // An installation without the new recovery helper, or a changed Setup
    // contract, needs the full installer once. Its new shell waits for sign-in.
    if !root.join("lotus-recovery.exe").is_file()
        || nickel_uwu::verify_symbol_cache().is_err()
        || !component(&root, &exe, DOCK).is_ok_and(|current| {
            current.components.maintenance == manifest.components.maintenance
        })
    {
        release.package = None;
        release.timing = InstallTiming::NextSignIn;
        return;
    }
    if let Ok(plan) = running_plan(&root, &exe, manifest, host::supports_trials()) {
        release.timing = plan;
    } else {
        release.package = None;
        release.timing = InstallTiming::NextSignIn;
    }
}

pub(super) fn verify(dir: &Path, manifest: &Manifest) -> Result<(), Error> {
    if !rollback::plain(dir)?
        || !rollback::plain(&dir.join(MANIFEST))?
        || Manifest::load(dir, &manifest.version).map_err(error)? != *manifest
    {
        return Err(Error::InvalidSource);
    }
    for name in FILES {
        if !rollback::plain(&dir.join(name))? {
            return Err(Error::InvalidSource);
        }
    }
    manifest.verify(dir).map_err(error)?;
    for name in &FILES[..3] {
        if installed::product_version(&dir.join(name))? != manifest.version {
            return Err(Error::InvalidSource);
        }
    }
    Ok(())
}

fn preflight(dir: &Path) -> Result<(), Error> {
    let mut child = Command::new(dir.join(SHELL))
        .arg("--verify-desktop")
        .current_dir(dir)
        .spawn()
        .map_err(error)?;
    let start = Instant::now();
    loop {
        if let Some(exit) = child.try_wait().map_err(error)? {
            return if exit.success() {
                Ok(())
            } else {
                Err(error(format!(
                    "Desktop compatibility check failed ({exit})"
                )))
            };
        }
        if start.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error("Desktop compatibility check timed out"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(super) fn prepare(
    root: &Path,
    manifest: &Manifest,
    archive: &Path,
) -> Result<(), Error> {
    let parent = root.join("releases");
    let dir = parent.join(&manifest.version);
    if !rollback::plain(&parent)? {
        fs::create_dir(&parent).map_err(error)?;
    }
    if rollback::plain(&dir)? {
        verify(&dir, manifest)?;
        return preflight(&dir);
    }
    let stage = tempfile::Builder::new()
        .prefix(".incoming-")
        .tempdir_in(&parent)
        .map_err(error)?;
    manifest.unpack(archive, stage.path()).map_err(error)?;
    verify(stage.path(), manifest)?;
    fs::write(
        stage
            .path()
            .join(super::super::POST_INSTALL_HEALTH_MARKER_NAME),
        manifest.version.as_bytes(),
    )
    .map_err(error)?;
    preflight(stage.path())?;
    // Same volume. No overwrites of existing releases, including failed trials.
    fs::rename(stage.path(), &dir).map_err(error)?;
    Ok(())
}
