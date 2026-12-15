use std::ffi::{OsStr, OsString};
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command};
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, OpenEventW, OpenProcess, PROCESS_SYNCHRONIZE,
    SYNCHRONIZATION_ACCESS_RIGHTS, SetEvent, WaitForMultipleObjects,
};
use windows::core::{HSTRING, PCWSTR};

use super::observer::TaskbarEventObserver;
use super::taskbar_windows::restore_verified_taskbars;
use crate::exclusive_taskbar::ExclusiveTaskbarError;
use crate::taskbar_state::TaskbarStateGuard;

pub(super) const GUARDIAN_ARGUMENT: &str = "--lotus-taskbar-guardian";
pub(super) const START_TIMEOUT: Duration = Duration::from_secs(5);
const HEALTH_CHECK_MS: u32 = 500;
const UI_PROGRESS_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) fn spawn(
    parent_process_id: u32,
    cancellation_event: &str,
    progress_event: &str,
) -> Result<Child, std::io::Error> {
    Command::new(std::env::current_exe()?)
        .arg(GUARDIAN_ARGUMENT)
        .arg(parent_process_id.to_string())
        .arg(cancellation_event)
        .arg(progress_event)
        .spawn()
}

pub(super) fn request<I, S>(
    arguments: I,
) -> Result<Option<(u32, String, String)>, ExclusiveTaskbarError>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut arguments = arguments.into_iter().map(Into::into);
    let Some(first) = arguments.next() else {
        return Ok(None);
    };
    if !argument_eq(&first, GUARDIAN_ARGUMENT) {
        return Ok(None);
    }
    let process_id = arguments
        .next()
        .and_then(|value| value.to_str().and_then(|value| value.parse::<u32>().ok()))
        .filter(|value| *value != 0)
        .ok_or(ExclusiveTaskbarError::InvalidGuardianArguments)?;
    let cancellation_event = arguments
        .next()
        .and_then(|value| value.into_string().ok())
        .filter(|value| !value.is_empty())
        .ok_or(ExclusiveTaskbarError::InvalidGuardianArguments)?;
    let progress_event = arguments
        .next()
        .and_then(|value| value.into_string().ok())
        .filter(|value| !value.is_empty())
        .ok_or(ExclusiveTaskbarError::InvalidGuardianArguments)?;
    if arguments.next().is_some() {
        return Err(ExclusiveTaskbarError::InvalidGuardianArguments);
    }

    Ok(Some((process_id, cancellation_event, progress_event)))
}

pub(super) fn run(
    parent_process_id: u32,
    cancellation_event: &str,
    progress_event: &str,
) -> Result<(), ExclusiveTaskbarError> {
    let parent = ProcessHandle::open(parent_process_id)?;
    let cancellation = Signal::open(cancellation_event)?;
    let progress = Signal::open(progress_event)?;
    let refresh = Signal::open(&format!("{progress_event}.Refresh"))?;
    let ready = Signal::open(&format!("{progress_event}.Ready"))?;
    ready.signal()?;
    let handles = [
        parent.0,
        cancellation.handle,
        progress.handle,
        refresh.handle,
    ];

    let mut takeover: Option<Takeover> = None;
    loop {
        // Parent death and cancellation take priority over a queued heartbeat.
        // All handles remain owned by this stack frame for the whole wait.
        let timeout = takeover
            .as_ref()
            .map_or(HEALTH_CHECK_MS, Takeover::timeout_ms);
        let wake = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
        if wake == WAIT_OBJECT_0 || wake.0 == WAIT_OBJECT_0.0 + 1 {
            return Ok(());
        }
        if wake.0 == WAIT_OBJECT_0.0 + 2 {
            if let Some(active) = takeover.as_mut() {
                active.last_progress = Instant::now();
            } else {
                takeover = Some(Takeover::start()?);
            }
        } else if wake.0 == WAIT_OBJECT_0.0 + 3 {
            if let Some(active) = takeover.as_mut() {
                active.observer.reassert_hidden();
                active.state.ensure_autohide()?;
            }
        } else if wake != WAIT_TIMEOUT {
            return Err(ExclusiveTaskbarError::ParentWait);
        }
        if let Some(active) = takeover.as_ref() {
            if active.observer.is_finished() {
                return Err(ExclusiveTaskbarError::EventObserverStopped);
            }
            if active.last_progress.elapsed() >= UI_PROGRESS_TIMEOUT {
                // Never allow a replacement observer while a detached one may still hide windows.
                if let Some(mut expired) = takeover.take()
                    && !expired.restore()
                {
                    return Err(ExclusiveTaskbarError::EventObserverStopped);
                }
            }
        }
    }
}

/// The observer and the auto-hide journal have one lifetime. All exits,
/// including failed waits and Explorer errors, unwind in the same order.
struct Takeover {
    observer: TaskbarEventObserver,
    state: TaskbarStateGuard,
    last_progress: Instant,
    stopped: bool,
}

impl Takeover {
    fn start() -> Result<Self, ExclusiveTaskbarError> {
        let last_progress = Instant::now();
        let state = TaskbarStateGuard::enable_autohide()?;
        let observer = TaskbarEventObserver::start()?;
        Ok(Self {
            observer,
            state,
            last_progress,
            stopped: false,
        })
    }

    fn timeout_ms(&self) -> u32 {
        u32::try_from(
            UI_PROGRESS_TIMEOUT
                .saturating_sub(self.last_progress.elapsed())
                .as_millis(),
        )
        .unwrap_or(HEALTH_CHECK_MS)
        .clamp(1, HEALTH_CHECK_MS)
    }

    fn restore(&mut self) -> bool {
        self.stopped = true;
        let joined = self.observer.shutdown();
        restore_verified_taskbars();
        let restored = self.state.restore().is_ok();
        crate::diagnostics::record_state(
            "exclusive_taskbar.guardian_restore",
            &[
                ("observer_stopped", u64::from(joined)),
                ("taskbar_restored", u64::from(restored)),
            ],
        );
        joined
    }
}

impl Drop for Takeover {
    fn drop(&mut self) {
        if !self.stopped {
            self.restore();
        }
    }
}

pub(super) struct Signal {
    handle: HANDLE,
    name: String,
}

impl Signal {
    pub(super) fn create(
        role: &str,
        manual_reset: bool,
    ) -> Result<Self, ExclusiveTaskbarError> {
        let name = format!(
            "Local\\Lotus.Taskbar{role}.{}.{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos())
        );
        Self::named(name, manual_reset)
    }

    pub(super) fn named(
        name: String,
        manual_reset: bool,
    ) -> Result<Self, ExclusiveTaskbarError> {
        let wide = HSTRING::from(&name);
        let handle =
            unsafe { CreateEventW(None, manual_reset, false, PCWSTR(wide.as_ptr())) }
                .map_err(|error| ExclusiveTaskbarError::ParentProcess(error.into()))?;
        Ok(Self { handle, name })
    }

    fn open(name: &str) -> Result<Self, ExclusiveTaskbarError> {
        let wide = HSTRING::from(name);
        let handle = unsafe {
            OpenEventW(
                EVENT_MODIFY_STATE | SYNCHRONIZATION_ACCESS_RIGHTS(PROCESS_SYNCHRONIZE.0),
                false,
                PCWSTR(wide.as_ptr()),
            )
        }
        .map_err(|error| ExclusiveTaskbarError::ParentProcess(error.into()))?;
        Ok(Self {
            handle,
            name: name.to_owned(),
        })
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn signal(&self) -> Result<(), ExclusiveTaskbarError> {
        unsafe { SetEvent(self.handle) }
            .map_err(|error| ExclusiveTaskbarError::ParentProcess(error.into()))
    }

    pub(super) fn wait_ready(&self, child: &Child) -> Result<(), ExclusiveTaskbarError> {
        let handles = [HANDLE(child.as_raw_handle()), self.handle];
        let timeout = u32::try_from(START_TIMEOUT.as_millis()).unwrap_or(5000);
        // Both owners remain alive through the wait. Prefer exit over a stale ready signal.
        let result = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
        if result == WAIT_OBJECT_0 {
            Err(ExclusiveTaskbarError::GuardianStopped)
        } else if result.0 == WAIT_OBJECT_0.0 + 1 {
            Ok(())
        } else if result == WAIT_TIMEOUT {
            Err(ExclusiveTaskbarError::GuardianTimedOut)
        } else {
            Err(ExclusiveTaskbarError::ParentWait)
        }
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

struct ProcessHandle(HANDLE);

impl ProcessHandle {
    fn open(process_id: u32) -> Result<Self, ExclusiveTaskbarError> {
        // SAFETY: The identifier is validated as nonzero and the requested right permits
        // waiting only; ownership of the returned handle transfers to this guard.
        unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, process_id) }
            .map(Self)
            .map_err(|error| ExclusiveTaskbarError::ParentProcess(error.into()))
    }
}

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: This guard owns the successful `OpenProcess` result exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn argument_eq(argument: &OsStr, expected: &str) -> bool {
    argument
        .to_str()
        .is_some_and(|value| value.eq_ignore_ascii_case(expected))
}
