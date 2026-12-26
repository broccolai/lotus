//! The outgoing dock proposes a complete release. Only its supervisor can
//! accept the proposal. Until commit the durable boot and live routes are unchanged.
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use lotus_framework_storage::{FileLease, JsonFile, JsonFormat, WriteMode};
use lotus_update::package::Manifest;
use serde::{Deserialize, Serialize};

use super::super::{POST_INSTALL_HEALTH_MARKER_NAME, lock_update_journal, owner};
use super::bundle::{self, error};
use super::{
    DOCK, Error, InstallTiming, SHELL, Selection, host, installed, installed_root,
    paths_equal, payload, rollback,
};
use crate::applications::window_tracker::process_image_path;

const REQUEST: &str = "lotus-live.json";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    host: owner::UpdateOwner,
    outgoing: owner::UpdateOwner,
    receipt: Option<[u8; 32]>,
    manifest: Manifest,
}

fn identity(pid: u32) -> Result<owner::UpdateOwner, Error> {
    owner::capture_owner(pid)?.ok_or(Error::InvalidSource)
}

pub(super) fn available(root: &Path) -> Result<FileLease, Error> {
    let path = root.join("lotus-live.lock");
    rollback::plain(&path)?;
    FileLease::try_acquire(&path)
        .map_err(error)?
        .ok_or(Error::JournalBusy)
}

pub(super) fn propose(root: &Path, manifest: Manifest) -> Result<(), Error> {
    let pid = host::supervisor_pid().ok_or(Error::UpdatesUnavailable)?;
    let request = Request {
        host: identity(pid)?,
        outgoing: identity(std::process::id())?,
        receipt: rollback::receipt(root)?,
        manifest,
    };
    let path = root.join(REQUEST);
    rollback::plain(&path)?;
    JsonFile::new(&path)
        .write(&request, JsonFormat::Compact, WriteMode::Replace)
        .map_err(error)?;
    Ok(())
}

// The outgoing Settings session must not report success for an ignored post.
// The supervisor consumes this file only when it accepts the handoff.
pub(super) fn dispatch(root: &Path, supervisor: &host::Supervisor) -> Result<(), Error> {
    let file = root.join(REQUEST);
    supervisor.request_trial().map_err(error)?;
    let start = Instant::now();
    while rollback::plain(&file)? {
        if !supervisor.active_sign_in() || start.elapsed().as_secs() >= 30 {
            return Err(Error::UpdatesUnavailable);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn fresh(file: &Path) -> bool {
    file.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age.as_secs() < 30)
}

pub struct LiveTrial {
    _pins: Vec<fs::File>,
    record: rollback::Record,
    _lease: FileLease,
    root: PathBuf,
    request: Request,
    next: Selection,
    path: PathBuf,
}

impl LiveTrial {
    pub fn claim(pid: u32) -> Result<Self, Error> {
        let exe = std::env::current_exe().map_err(Error::CurrentExecutable)?;
        let root = installed_root(&exe).ok_or(Error::InvalidSource)?;
        let lease = available(&root)?;
        let _guard = lock_update_journal()?;
        let file = root.join(REQUEST);
        if !rollback::plain(&file)? || !fresh(&file) {
            return Err(Error::InvalidSource);
        }
        let request: Request = JsonFile::new(&file)
            .with_limit(32768)
            .read()
            .map_err(error)?
            .ok_or(Error::InvalidSource)?;
        let version = &request.manifest.version;
        request.manifest.validate(version).map_err(error)?;
        if identity(std::process::id())? != request.host
            || identity(pid)? != request.outgoing
            || rollback::receipt(&root)? != request.receipt
            || !host::selected_by_policy(&root.join(SHELL))
            || !host::responsive(pid)
            || host::another_desktop(pid)
            || host::ending_session()
        {
            return Err(Error::InvalidSource);
        }
        installed::check_target(&root, version)?;
        let previous = process_image_path(pid).ok_or(Error::InvalidSource)?;
        if !paths_equal(&previous, &super::dock_payload(&exe.with_file_name(DOCK))?) {
            return Err(Error::InvalidSource);
        }
        let timing = bundle::running_plan(&root, &previous, &request.manifest, true)?;
        if !matches!(
            timing,
            InstallTiming::RestartDock | InstallTiming::RestartDockAndSignIn
        ) {
            return Err(Error::InvalidSource);
        }
        let old = installed::product_version(&previous)?;
        installed::require_newer(version, &old)?;
        let dir = payload(&root, version)?;
        let marker = dir.join(POST_INSTALL_HEALTH_MARKER_NAME);
        if !rollback::plain(&marker)?
            || fs::read(&marker).map_err(error)? != version.as_bytes()
        {
            return Err(Error::InvalidSource);
        }
        // Pin the same files through child startup so the host never hashes the
        // whole release on its message thread. The child only needs read access.
        let pins = lotus_update::package::FILES
            .into_iter()
            .chain([
                lotus_update::package::MANIFEST,
                POST_INSTALL_HEALTH_MARKER_NAME,
            ])
            .map(|name| {
                fs::File::options()
                    .read(true)
                    .share_mode(1)
                    .open(dir.join(name))
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(error)?;
        bundle::verify(&dir, &request.manifest)?;
        let mut next = Selection::for_update(
            version.clone(),
            timing,
            (!paths_equal(&previous, &root.join(DOCK))).then_some(old),
        );
        let record = rollback::prepare(&root, &mut next)?;
        Ok(Self {
            _pins: pins,
            record,
            _lease: lease,
            root,
            request,
            next,
            path: dir.join(DOCK),
        })
    }

    pub fn accept(&self, pid: u32) -> Result<(), Error> {
        let file = self.root.join(REQUEST);
        if !fresh(&file)
            || identity(pid)? != self.request.outgoing
            || host::ending_session()
            || host::another_desktop(pid)
            || !host::responsive(pid)
            || rollback::receipt(&self.root)? != self.request.receipt
            || !host::selected_by_policy(&self.root.join(SHELL))
        {
            return Err(Error::UpdatesUnavailable);
        }
        fs::remove_file(file).map_err(error)?;
        crate::diagnostics::record_message("update.trial", &self.request.manifest.version);
        Ok(())
    }

    pub fn candidate(&self) -> &Path {
        &self.path
    }

    pub fn commit(&self, pid: u32) -> Result<(), Error> {
        let _guard = lock_update_journal()?;
        let root = &self.root;
        if rollback::receipt(root)? != self.request.receipt
            || !host::selected_by_policy(&root.join(SHELL))
            || !process_image_path(pid).is_some_and(|p| paths_equal(&p, &self.path))
        {
            return Err(Error::InvalidSource);
        }
        let version = &self.request.manifest.version;
        installed::check_target(root, version)?;

        if host::ending_session()
            || host::another_desktop(pid)
            || !host::can_arm_trial()
            || !host::responsive(pid)
        {
            return Err(Error::UpdatesUnavailable);
        }
        rollback::commit(root, &self.next, &self.record)?;
        crate::diagnostics::record_message("update.committed", version);
        Ok(())
    }
}
