//! Staging and interactive installer ownership for per-user desktop apps.
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{fmt, fs, io};

use lotus_framework_storage::FileLease;

use crate::feed::StableManifest;
use crate::stable::Feed;
use crate::{StageLayout, UpdateStatus, Version, compare, installer};

/// App identity and installer byte limit for interactive update staging.
#[derive(Clone, Copy)]
pub struct Policy {
    pub product: &'static str,
    pub maximum: NonZeroU64,
}

const STAGE_PREFIX: &str = "stage-";

#[derive(Clone, Debug)]
pub struct Staged {
    pub release: StableManifest,
    files: Arc<StageFiles>,
}

struct StageFiles {
    policy: Policy,
    root: PathBuf,
    directory: PathBuf,
    version: String,
    handed_off: AtomicBool,
    _lease: FileLease,
}

impl fmt::Debug for StageFiles {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StageFiles")
            .field("directory", &self.directory)
            .finish_non_exhaustive()
    }
}

impl Drop for StageFiles {
    fn drop(&mut self) {
        if !*self.handed_off.get_mut()
            && let Ok(layout) = self.policy.layout(&self.root)
        {
            let _ = layout.cleanup(&self.directory, |bytes| {
                version_marker(bytes, &self.version)
            });
        }
    }
}

impl Policy {
    fn layout(self, root: &Path) -> Result<StageLayout<'_>, String> {
        StageLayout::new(root, self.product, STAGE_PREFIX)
            .map_err(|error| error.to_string())
    }

    /// Clear abandoned stages while holding the app update lease.
    pub fn recover(self, root: &Path) {
        if !root.is_dir() {
            return;
        }
        if let Ok(Some(_lease)) = FileLease::try_acquire(&root.join("update.lock")) {
            self.cleanup_staging(root);
        }
    }

    fn cleanup_staging(self, root: &Path) {
        let (Ok(layout), Ok(entries)) = (self.layout(root), fs::read_dir(root)) else {
            return;
        };
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with(STAGE_PREFIX)
            {
                let _ = layout.cleanup(&entry.path(), |bytes| {
                    let version = std::str::from_utf8(bytes).map_err(io::Error::other)?;
                    let parsed = Version::parse(version).map_err(io::Error::other)?;
                    version_marker(bytes, &parsed.to_string())
                });
            }
        }
    }

    /// Acquire the app lease and stage a validated installer.
    ///
    /// # Errors
    /// Reports busy leases, download errors and invalid or unwritable installers.
    pub fn stage(
        self,
        root: PathBuf,
        feed: &Feed<'_>,
        release: StableManifest,
    ) -> Result<Staged, String> {
        fs::create_dir_all(&root).map_err(|error| error.to_string())?;
        let lease = FileLease::try_acquire(&root.join("update.lock"))
            .map_err(|error| error.to_string())?
            .ok_or("Another window already has an update in progress.")?;
        self.cleanup_staging(&root);

        let directory = feed
            .stage(&release, &self.layout(&root)?, |_| {
                Ok(release.version.as_bytes().to_vec())
            })
            .map_err(|error| error.to_string())?;
        let files = Arc::new(StageFiles {
            policy: self,
            root,
            directory,
            version: release.version.clone(),
            handed_off: AtomicBool::new(false),
            _lease: lease,
        });
        Ok(Staged { release, files })
    }
}

impl Staged {
    /// Reverify the installer and start interactive Setup.
    ///
    /// # Errors
    /// Rejects an obsolete release or invalid stage and reports launch failures.
    pub fn launch(&self, current: &Version) -> Result<(), String> {
        if self.files.handed_off.swap(true, Ordering::AcqRel) {
            return Err("This installer has already been opened.".into());
        }
        let result = self.start_setup(current);
        if result.is_err() {
            self.files.handed_off.store(false, Ordering::Release);
        }
        result
    }

    fn start_setup(&self, current: &Version) -> Result<(), String> {
        let verified = self
            .release
            .validate(self.files.policy.product, self.files.policy.maximum)
            .map_err(|error| error.to_string())?;
        if compare(current, &verified.version) != UpdateStatus::Available {
            return Err("This update is no longer newer than the app.".into());
        }
        let files = &self.files;
        let installer = files
            .policy
            .layout(&files.root)?
            .verified_installer(
                &files.directory,
                verified.artifact,
                files.policy.maximum,
                |bytes| version_marker(bytes, &files.version),
            )
            .map_err(|error| error.to_string())?;
        installer::launch_interactive(&installer).map_err(|error| error.to_string())?;
        Ok(())
    }
}

fn version_marker(bytes: &[u8], version: &str) -> io::Result<()> {
    if bytes == version.as_bytes() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "The staged update changed",
        ))
    }
}
