use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;

/// Serializes update state across processes. Keep the lock file at a stable path;
/// removing it would allow a new owner to lock a different file at the same name.
pub struct UpdateStateLock {
    file: File,
}

impl UpdateStateLock {
    pub fn try_acquire(path: &Path) -> io::Result<Option<Self>> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

impl Drop for UpdateStateLock {
    fn drop(&mut self) {
        // Closing alone can leave the lock alive in a briefly inherited Unix file
        // description while another thread spawns a child. Release this lease now.
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static NEXT_PATH: AtomicU64 = AtomicU64::new(0);

    struct LockPath(std::path::PathBuf);

    impl LockPath {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!(
                "lotus-state-lock-test-{}-{}",
                std::process::id(),
                NEXT_PATH.fetch_add(1, Ordering::Relaxed),
            )))
        }
    }

    impl Drop for LockPath {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn competing_handles_cannot_acquire_until_owner_drops() {
        let path = LockPath::new();
        let owner = UpdateStateLock::try_acquire(&path.0).unwrap().unwrap();
        assert!(UpdateStateLock::try_acquire(&path.0).unwrap().is_none());
        drop(owner);
        assert!(UpdateStateLock::try_acquire(&path.0).unwrap().is_some());
    }

    #[test]
    fn dropping_owner_releases_even_a_shared_file_description() {
        let path = LockPath::new();
        let owner = UpdateStateLock::try_acquire(&path.0).unwrap().unwrap();
        let inherited_file = owner.file.try_clone().unwrap();
        assert!(UpdateStateLock::try_acquire(&path.0).unwrap().is_none());
        drop(owner);
        assert!(UpdateStateLock::try_acquire(&path.0).unwrap().is_some());
        drop(inherited_file);
    }

    #[test]
    fn another_process_observes_ownership_and_release() {
        let path = LockPath::new();
        let owner = UpdateStateLock::try_acquire(&path.0).unwrap().unwrap();
        let probe = |expected: &str| {
            Command::new(std::env::current_exe().unwrap())
                .arg("--exact")
                .arg("state_lock::tests::child_lock_probe")
                .env("LOTUS_TEST_UPDATE_LOCK", &path.0)
                .env("LOTUS_TEST_UPDATE_LOCK_EXPECTED", expected)
                .output()
                .unwrap()
        };
        let locked = probe("locked");
        assert!(locked.status.success(), "{locked:?}");
        drop(owner);
        let free = probe("free");
        assert!(free.status.success(), "{free:?}");
    }

    #[test]
    fn child_lock_probe() {
        let Some(path) = std::env::var_os("LOTUS_TEST_UPDATE_LOCK") else {
            return;
        };
        let lock = UpdateStateLock::try_acquire(Path::new(&path)).unwrap();
        match std::env::var("LOTUS_TEST_UPDATE_LOCK_EXPECTED").as_deref() {
            Ok("locked") => assert!(lock.is_none()),
            Ok("free") => assert!(lock.is_some()),
            expected => panic!("invalid lock probe expectation: {expected:?}"),
        }
    }
}
