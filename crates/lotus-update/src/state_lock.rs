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
