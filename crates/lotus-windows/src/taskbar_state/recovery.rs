//! One record per Windows user and session. A non-shared handle is the
//! ownership lease. Windows releases it even if both Lotus processes die.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;

use super::{ABS_AUTOHIDE, TaskbarState};

pub(super) struct RecoveryFile(File);

impl RecoveryFile {
    pub(super) fn open() -> io::Result<Self> {
        let mut session = 0;
        // SAFETY: the output is writable and the query concerns this process.
        unsafe { ProcessIdToSessionId(std::process::id(), &raw mut session) }
            .map_err(io::Error::other)?;
        let directory = PathBuf::from(
            std::env::var_os("LOCALAPPDATA")
                .ok_or_else(|| io::Error::other("LOCALAPPDATA unavailable"))?,
        )
        .join("Lotus");
        fs::create_dir_all(&directory)?;
        Self::acquire(&directory.join(format!("taskbar-{session}.recovery")))
    }

    fn acquire(path: &Path) -> io::Result<Self> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(path)
            .map(Self)
    }

    pub(super) fn read(&mut self) -> io::Result<Option<TaskbarState>> {
        self.0.rewind()?;
        let mut bytes = [0; 5];
        match self.0.metadata()?.len() {
            0 => return Ok(None),
            5 => self.0.read_exact(&mut bytes)?,
            _ => return Err(io::Error::other("invalid taskbar record length")),
        }
        match &bytes {
            b"LT1:0" => Ok(Some(TaskbarState(0))),
            b"LT1:1" => Ok(Some(TaskbarState(ABS_AUTOHIDE))),
            _ => Err(io::Error::other("invalid taskbar record")),
        }
    }

    pub(super) fn begin(&mut self, state: TaskbarState) -> io::Result<()> {
        self.0.rewind()?;
        self.0.write_all(if state.has_autohide() {
            b"LT1:1"
        } else {
            b"LT1:0"
        })?;
        self.0.sync_all()
    }

    pub(super) fn clear(&mut self) -> io::Result<()> {
        self.0.set_len(0)?;
        self.0.sync_all()
    }
}
