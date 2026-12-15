use std::mem::size_of;

mod recovery;
use recovery::RecoveryFile;
use thiserror::Error;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::UI::Shell::{
    ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
use windows::core::{PCWSTR, w};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskbarState(u32);

impl TaskbarState {
    pub const fn bits(self) -> u32 {
        self.0
    }

    const fn has_autohide(self) -> bool {
        self.0 & ABS_AUTOHIDE != 0
    }

    const fn with_autohide(self) -> Self {
        Self(self.0 | ABS_AUTOHIDE)
    }
}

#[derive(Debug, Error)]
pub enum TaskbarStateError {
    #[error("cannot secure or read the taskbar recovery record: {0}")]
    Recovery(#[from] std::io::Error),
    #[error("the Windows taskbar window could not be found")]
    MissingTaskbar,
    #[error("taskbar state value {0} does not fit the native state domain")]
    StateOutOfRange(usize),
    #[error("taskbar rejected state flags 0x{requested:08X}")]
    SetRejected { requested: u32 },
    #[error("taskbar state guard has already been restored")]
    AlreadyRestored,
}

pub struct TaskbarStateGuard {
    journal: StateJournal<ShellTaskbarState>,
}

impl TaskbarStateGuard {
    pub fn enable_autohide() -> Result<Self, TaskbarStateError> {
        let recovery = RecoveryFile::open()?;
        StateJournal::enable(ShellTaskbarState, recovery).map(|journal| Self { journal })
    }

    pub(crate) fn recover_abandoned() -> Result<(), TaskbarStateError> {
        let mut recovery = RecoveryFile::open()?;
        if let Some(original) = recovery.read()? {
            crate::exclusive_taskbar::restore_verified_taskbars();
            restore_baseline(&mut ShellTaskbarState, original)?;
            recovery.clear()?;
        }
        Ok(())
    }

    pub fn ensure_autohide(&mut self) -> Result<bool, TaskbarStateError> {
        self.journal.ensure_autohide()
    }

    pub fn restore(&mut self) -> Result<bool, TaskbarStateError> {
        self.journal.restore()
    }

    pub const fn original_state(&self) -> TaskbarState {
        self.journal.original
    }
}

trait TaskbarStateApi {
    fn state(&mut self) -> Result<TaskbarState, TaskbarStateError>;
    fn set_state(&mut self, state: TaskbarState) -> Result<(), TaskbarStateError>;
}

struct StateJournal<B: TaskbarStateApi> {
    backend: B,
    original: TaskbarState,
    recovery: RecoveryFile,
    restored: bool,
}

impl<B: TaskbarStateApi> StateJournal<B> {
    fn enable(
        mut backend: B,
        mut recovery: RecoveryFile,
    ) -> Result<Self, TaskbarStateError> {
        let current = backend.state()?;
        // An unlocked pending record outlived its owner. Carry its baseline
        // through a restart without toggling the shell off and back on.
        let original = if let Some(original) = recovery.read()? {
            original
        } else {
            recovery.begin(current)?;
            current
        };
        let mut journal = Self {
            backend,
            original,
            recovery,
            restored: false,
        };
        let _ = journal.ensure_autohide()?;
        Ok(journal)
    }

    fn ensure_autohide(&mut self) -> Result<bool, TaskbarStateError> {
        if self.restored {
            return Err(TaskbarStateError::AlreadyRestored);
        }
        let current = self.backend.state()?;
        if current.has_autohide() {
            return Ok(false);
        }
        self.backend.set_state(current.with_autohide())?;
        Ok(true)
    }

    fn restore(&mut self) -> Result<bool, TaskbarStateError> {
        if self.restored {
            return Ok(false);
        }
        let changed = restore_baseline(&mut self.backend, self.original)?;
        self.recovery.clear()?;
        self.restored = true;
        Ok(changed)
    }
}

fn restore_baseline(
    backend: &mut impl TaskbarStateApi,
    original: TaskbarState,
) -> Result<bool, TaskbarStateError> {
    let current = backend.state()?;
    // Lotus only turns auto-hide on. Preserve unrelated flags and any manual
    // switch back to a visible taskbar, including during crash recovery.
    if original.has_autohide() || !current.has_autohide() {
        return Ok(false);
    }
    let requested = TaskbarState(current.bits() & !ABS_AUTOHIDE);
    backend.set_state(requested)?;
    if backend.state()?.has_autohide() {
        return Err(TaskbarStateError::SetRejected {
            requested: requested.bits(),
        });
    }
    Ok(true)
}

impl<B: TaskbarStateApi> Drop for StateJournal<B> {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

struct ShellTaskbarState;

impl TaskbarStateApi for ShellTaskbarState {
    fn state(&mut self) -> Result<TaskbarState, TaskbarStateError> {
        let mut data = appbar_data(None)?;
        let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &raw mut data) };
        u32::try_from(state)
            .map(TaskbarState)
            .map_err(|_| TaskbarStateError::StateOutOfRange(state))
    }

    fn set_state(&mut self, state: TaskbarState) -> Result<(), TaskbarStateError> {
        let parameter = isize::try_from(state.bits())
            .map_err(|_| TaskbarStateError::StateOutOfRange(state.bits() as usize))?;
        let mut data = appbar_data(Some(parameter))?;
        let accepted = unsafe { SHAppBarMessage(ABM_SETSTATE, &raw mut data) };
        if accepted == 0 {
            return Err(TaskbarStateError::SetRejected {
                requested: state.bits(),
            });
        }
        Ok(())
    }
}

fn appbar_data(parameter: Option<isize>) -> Result<APPBARDATA, TaskbarStateError> {
    let size = u32::try_from(size_of::<APPBARDATA>())
        .map_err(|_| TaskbarStateError::StateOutOfRange(size_of::<APPBARDATA>()))?;
    Ok(APPBARDATA {
        cbSize: size,
        hWnd: taskbar_window()?,
        lParam: LPARAM(parameter.unwrap_or_default()),
        ..APPBARDATA::default()
    })
}

fn taskbar_window() -> Result<windows::Win32::Foundation::HWND, TaskbarStateError> {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }
        .map_err(|_| TaskbarStateError::MissingTaskbar)
}
