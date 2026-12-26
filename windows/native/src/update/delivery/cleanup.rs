//! Collect only complete, identifiable releases. Never recursively remove a
//! directory or scan the user's profile. Legacy Setup owns pre-bundle files.
use std::fs::{self, File};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

use lotus_update::package::{FILES, MANIFEST, Manifest};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Storage::FileSystem::DELETE;

use super::super::{POST_INSTALL_HEALTH_MARKER_NAME as MARKER, lock_update_journal};
use super::bundle::{error, verify};
use super::{
    Error, SHELL, host, installed, installed_root, paths_equal, rollback, selection, trial,
};

pub(crate) fn after_health() -> Result<(), Error> {
    let exe = std::env::current_exe().map_err(Error::CurrentExecutable)?;
    let Some(root) = installed_root(&exe) else {
        return Ok(());
    };
    let _lease = trial::available(&root)?;
    let keep = {
        let _journal = lock_update_journal()?;
        if !rollback::plain(&root.join("lotus-recovery.exe"))?
            || !rollback::healthy(&root)?
            || !host::Supervisor::inherited().is_some_and(|s| s.update_ready())
        {
            return Ok(());
        }
        let Some(keep) = selection(&root)? else {
            return Ok(());
        };
        keep
    };
    collect(&root, |version| {
        installed::require_newer(&keep.version, version).is_ok()
            && keep.previous_dock.as_deref() != Some(version)
            && keep.settings_for_dock.as_deref() != Some(version)
    })
}

// Only the installed recovery helper is invoked by the uninstaller, after
// verifying Explorer, removal of the policy and acquisition of the profile lease.
pub fn uninstall_releases() -> Result<(), Error> {
    let exe = std::env::current_exe().map_err(Error::CurrentExecutable)?;
    let root = installed_root(&exe).ok_or(Error::InvalidSource)?;
    if !paths_equal(&exe, &root.join("lotus-recovery.exe"))
        || host::selected_by_policy(&root.join(SHELL))
        || host::running()
        || !crate::desktop::explorer_ready()
        || rollback::plain(&root.join(super::RECEIPT))?
    {
        return Err(Error::UpdatesUnavailable);
    }
    let _lease = trial::available(&root)?;
    let _journal = lock_update_journal()?;
    collect(&root, |_| true)
}

fn collect(root: &Path, eligible: impl Fn(&str) -> bool) -> Result<(), Error> {
    let parent = root.join("releases");
    if !rollback::plain(root)? || !rollback::plain(&parent)? {
        return Ok(());
    }
    for entry in fs::read_dir(&parent).map_err(error)? {
        let entry = entry.map_err(error)?;
        let name = entry.file_name();
        if let Some(version) = name.to_str()
            && semver::Version::parse(version).is_ok_and(|v| v.to_string() == version)
            && eligible(version)
            && let Err(e) = retire(&entry.path(), version)
        {
            crate::diagnostics::record_error("update.keep_release", &e);
        }
    }
    let _ = fs::remove_dir(parent);
    Ok(())
}

fn retire(dir: &Path, version: &str) -> Result<(), Error> {
    if !rollback::plain(dir)? || !rollback::plain(&dir.join(MANIFEST))? {
        return Ok(());
    }
    let mut names = FILES.to_vec();
    names.push(MANIFEST);
    let marker = dir.join(MARKER);
    if rollback::plain(&marker)? {
        if fs::metadata(&marker).map_err(error)?.len() != version.len() as u64
            || fs::read(&marker).map_err(error)? != version.as_bytes()
        {
            return Ok(());
        }
        names.push(MARKER);
    }
    if fs::read_dir(dir).map_err(error)?.count() != names.len() {
        return Ok(());
    }
    let manifest = Manifest::load(dir, version).map_err(error)?;
    verify(dir, &manifest)?;
    // Refuse an in-use image or any open handle before removing the first file.
    let handles = names
        .iter()
        .map(|name| {
            File::options()
                .access_mode(GENERIC_READ.0 | DELETE.0)
                .share_mode(0)
                .open(dir.join(name))
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    drop(handles);
    for name in names {
        fs::remove_file(dir.join(name)).map_err(error)?;
    }
    fs::remove_dir(dir).map_err(error)
}
