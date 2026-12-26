//! Recovery runs synchronously even when the shell launch worker is unavailable.
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::System::Threading::{
    CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SMTO_ERRORONEXIT, SendMessageTimeoutW, WM_NULL,
};
use windows::core::{PCWSTR, w};

use crate::applications::window_tracker::process_image_path;
use crate::desktop::{host, shell_present};

const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(250);

pub fn return_to_windows() -> Result<(), Box<dyn std::error::Error>> {
    if stand_down() {
        return Ok(());
    }
    let windows = host::windows_directory()?;
    let explorer = windows.join("explorer.exe");

    // The Welcome guard and launcher can observe the same exit. Some callers
    // already hold the supervisor lease. Use a separate session-local claim.
    // SAFETY: Only the first creator retains a non-inheritable handle. No
    // thread owns the mutex. Closing the last handle retires the claim.
    let claim = unsafe {
        let handle = CreateMutexW(None, false, w!(r"Local\Lotus.ExplorerRecovery"))?;
        let first = GetLastError() != ERROR_ALREADY_EXISTS;
        first.then_some(OwnedHandle::from_raw_handle(handle.0))
    };
    let (mut phase, budget) = if claim.is_some() {
        (Phase::Waiting, TIMEOUT)
    } else {
        (Phase::Observing, TIMEOUT * 2)
    };
    let mut deadline = Instant::now() + budget;
    let mut vacant = false;
    loop {
        let state = observe(&explorer);
        if stand_down() {
            return Ok(());
        }
        let expired = Instant::now() >= deadline;
        match phase.step(state, vacant, expired) {
            Step::Done => return Ok(()),
            Step::Wait => {}
            Step::Failed => {
                return Err(
                    "Concurrent Explorer recovery did not confirm readiness.".into()
                );
            }
            Step::Leave => {
                return Err("Another desktop owns the shell. Left it untouched.".into());
            }
            Step::TaskManager => break,
            Step::Launch => {
                // A late registration still vetoes launch at the deadline.
                if shell_present() {
                    if expired {
                        break;
                    }
                    vacant = false;
                    continue;
                }
                if stand_down() {
                    return Ok(());
                }
                if let Err(error) = Command::new(&explorer).spawn() {
                    crate::diagnostics::record_error("shell.explorer_start", &error);
                    break;
                }
                phase = Phase::Launched;
                deadline = Instant::now() + TIMEOUT;
            }
        }
        vacant = state == State::Vacant;
        std::thread::sleep(POLL);
    }

    match observe(&explorer) {
        State::Ready => return Ok(()),
        State::Foreign => {
            return Err("Another desktop owns the shell. Left it untouched.".into());
        }
        State::Pending | State::Vacant => {}
    }
    if stand_down() {
        return Ok(());
    }
    Command::new(windows.join(r"System32\Taskmgr.exe")).spawn()?;
    Err("Explorer desktop and taskbar did not respond. Requested Task Manager.".into())
}

fn stand_down() -> bool {
    host::ending_session() || host::running()
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum State {
    Vacant,
    Pending,
    Foreign,
    Ready,
}

#[derive(Clone, Copy)]
enum Phase {
    Observing,
    Waiting,
    Launched,
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Wait,
    Launch,
    Done,
    Leave,
    Failed,
    TaskManager,
}

impl Phase {
    fn step(self, state: State, was_vacant: bool, expired: bool) -> Step {
        match (self, state) {
            (_, State::Ready) => Step::Done,
            (Self::Waiting, State::Vacant) if was_vacant || expired => Step::Launch,
            _ if !expired => Step::Wait,
            (_, State::Foreign) => Step::Leave,
            (Self::Observing, _) => Step::Failed,
            _ => Step::TaskManager,
        }
    }
}

pub(crate) fn explorer_ready() -> bool {
    host::windows_directory()
        .is_ok_and(|dir| matches!(observe(&dir.join("explorer.exe")), State::Ready))
}

fn observe(explorer: &Path) -> State {
    let Some(owner @ (desktop, pid)) = host::desktop_owner() else {
        return if shell_present() {
            State::Pending
        } else {
            State::Vacant
        };
    };
    if pid == 0 || host::departing_browser(owner) {
        return State::Pending;
    }

    // Pin the process across image lookup and both sends. A recycled PID
    // cannot validate a dead process even if Windows also reuses an HWND.
    // SAFETY: The handle is only polled, never used to change process state.
    let Ok(process) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
        return State::Pending;
    };
    let _process = unsafe { OwnedHandle::from_raw_handle(process.0) };
    let Some(image) = process_image_path(pid) else {
        return State::Pending;
    };
    let state = if !image.as_os_str().eq_ignore_ascii_case(explorer.as_os_str()) {
        State::Foreign
    } else if let Some(tray) = primary_tray(pid)
        && responds(desktop)
        && responds(tray)
        && primary_tray(pid) == Some(tray)
    {
        State::Ready
    } else {
        State::Pending
    };
    if host::desktop_owner() != Some(owner)
        || host::departing_browser(owner)
        || unsafe { WaitForSingleObject(process, 0) } != WAIT_TIMEOUT
    {
        return State::Pending;
    }
    state
}

fn primary_tray(pid: u32) -> Option<HWND> {
    // SAFETY: Borrow top-level windows by class, including auto-hidden trays.
    // A second primary receiver makes ownership ambiguous during handoff.
    unsafe {
        let class = w!("Shell_TrayWnd");
        let tray = FindWindowW(class, PCWSTR::null()).ok()?;
        let mut owner = 0;
        GetWindowThreadProcessId(tray, Some(&raw mut owner));
        (owner == pid && FindWindowExW(None, Some(tray), class, PCWSTR::null()).is_err())
            .then_some(tray)
    }
}

fn responds(window: HWND) -> bool {
    // SAFETY: WM_NULL carries no pointers. Bound each cross-process call and
    // reject a receiver destroyed while the message is in flight.
    unsafe {
        SendMessageTimeoutW(
            window,
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
            150,
            None,
        )
        .0 != 0
    }
}

#[cfg(test)]
mod tests {
    use super::{Phase, State, Step};

    #[test]
    fn only_the_recovery_owner_can_launch_and_only_once() {
        use Phase::{Launched, Observing, Waiting};
        use State::{Foreign, Pending, Ready, Vacant};

        for (phase, state, was_vacant, expired, expected) in [
            (Waiting, Vacant, false, false, Step::Wait),
            (Waiting, Vacant, true, false, Step::Launch),
            (Waiting, Pending, true, false, Step::Wait),
            (Waiting, Foreign, true, true, Step::Leave),
            (Waiting, Pending, false, true, Step::TaskManager),
            (Launched, Vacant, true, false, Step::Wait),
            (Launched, Vacant, true, true, Step::TaskManager),
            (Launched, Pending, false, false, Step::Wait),
            (Launched, Ready, false, true, Step::Done),
            (Observing, Vacant, true, false, Step::Wait),
            (Observing, Pending, false, true, Step::Failed),
            (Observing, Ready, false, false, Step::Done),
        ] {
            assert_eq!(phase.step(state, was_vacant, expired), expected);
        }
    }
}
