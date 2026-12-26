use std::path::Path;

use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::core::{HSTRING, w};

use super::rollback::plain;
use super::{DOCK, Error, SHELL, Selection, host, paths_equal, payload, selection};
use crate::applications::window_tracker::process_image_path;
use crate::update::{POST_INSTALL_HEALTH_MARKER_NAME, owner};

pub(super) fn require_newer(target: &str, baseline: &str) -> Result<(), Error> {
    let parse = |s: &str| semver::Version::parse(s).map_err(|_| Error::InvalidSource);
    if target.eq_ignore_ascii_case(baseline)
        || !parse(target)?.cmp_precedence(&parse(baseline)?).is_gt()
    {
        return Err(Error::UpdatesUnavailable);
    }
    Ok(())
}

pub(super) fn check_target(root: &Path, target: &str) -> Result<Option<Selection>, Error> {
    plain(root)?;
    plain(&root.join(SHELL))?;
    require_newer(target, &product_version(&root.join(SHELL))?)?;
    let selected = selection(root)?;
    if let Some(s) = &selected {
        require_newer(target, &s.version)?;
        payload(root, &s.version)?;
    }
    // Setup verifies the packaged hashes. Don't let a junction redirect
    // a new copy or a retry into another release.
    let releases = root.join("releases");
    let dir = releases.join(target);
    plain(&releases)?;
    if plain(&dir)? {
        for name in [
            SHELL,
            DOCK,
            "lotus-settings.exe",
            lotus_update::package::MANIFEST,
            "lotus-notices.txt",
            POST_INSTALL_HEALTH_MARKER_NAME,
        ] {
            if !plain(&dir.join(name))? {
                return Err(Error::InvalidSource);
            }
        }
    }
    Ok(selected)
}

pub(super) fn supervisor_version(root: &Path) -> Result<String, Error> {
    let pid = host::supervisor_pid().ok_or(Error::UpdatesUnavailable)?;
    let process = owner::capture_owner(pid)?.ok_or(Error::UpdatesUnavailable)?;
    let image = process_image_path(pid).ok_or(Error::UpdatesUnavailable)?;
    let version = product_version(&image)?;
    if (!paths_equal(&image, &root.join(SHELL))
        && !paths_equal(&image, &payload(root, &version)?.join(SHELL)))
        || host::supervisor_pid() != Some(pid)
        || !process.is_running()?
    {
        return Err(Error::UpdatesUnavailable);
    }
    Ok(version)
}

// Setup's DisplayVersion can advance before publication. Read the exact
// prerelease string emitted by windows/resource.rs, not the numeric tuple.
pub(super) fn product_version(image: &Path) -> Result<String, Error> {
    let name = HSTRING::from(image);
    // SAFETY: The path is terminated and the buffer holds at least size bytes.
    let size = unsafe { GetFileVersionInfoSizeW(&name, None) };
    if size == 0 || size > 1024 * 1024 {
        return Err(Error::InvalidSource);
    }
    let mut data = vec![0_u16; (size as usize).div_ceil(2)];
    let block = data.as_mut_ptr().cast();
    let mut value = std::ptr::null_mut();
    let mut len = 0;
    // SAFETY: Both outputs are local. The returned pointer is only used to
    // locate a checked slice of the still-owned version resource.
    unsafe {
        GetFileVersionInfoW(&name, None, size, block).map_err(|_| Error::InvalidSource)?;
        if !VerQueryValueW(
            block,
            w!(r"\StringFileInfo\000004b0\ProductVersion"),
            &raw mut value,
            &raw mut len,
        )
        .as_bool()
        {
            return Err(Error::InvalidSource);
        }
    }
    let offset = value
        .addr()
        .checked_sub(block.addr())
        .ok_or(Error::InvalidSource)?
        / 2;
    let text = data
        .get(offset..)
        .and_then(|s| s.get(..len as usize))
        .and_then(|s| s.strip_suffix(&[0]))
        .ok_or(Error::InvalidSource)?;
    String::from_utf16(text).map_err(|_| Error::InvalidSource)
}
