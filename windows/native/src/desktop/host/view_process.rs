//! Shell32 and the controller share a child process. Keep third-party desktop
//! extensions outside the supervisor and dock so both survive a child crash.
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetPropW, GetShellWindow, GetWindowThreadProcessId, PostThreadMessageW, RemovePropW,
    SetPropW, WM_QUIT,
};
use windows::core::{PCWSTR, w};

use super::{Supervisor, desktop_view};
use crate::diagnostics::child::{Report, Role, Stage};
use crate::diagnostics::record_message;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const CHILD: PCWSTR = w!("Lotus.DesktopView.Process");
const READY: PCWSTR = w!("Lotus.DesktopView.Ready");
const LOG: &str = "shell.desktop_view";

pub(super) fn owns(host: HWND, pid: u32) -> bool {
    // SAFETY: This is a scalar process ID on the verified host window.
    pid != 0 && unsafe { GetPropW(host, CHILD) }.0.addr() == pid as usize
}

fn available(host: HWND) -> bool {
    // The dock may already be running when replacing a crashed browser.
    let dock = unsafe { GetPropW(host, super::RESPONSIVE_DOCK) }.0.addr();
    !super::desktop_present()
        && !super::another_tray(u32::try_from(dock).unwrap_or_default())
}

pub(super) fn ready(window: HWND) -> Result<()> {
    // SAFETY: Publish only on our own registered desktop. The browser STA
    // owns the window while the controller reports readiness.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&raw mut pid));
        if pid != std::process::id() || GetShellWindow() != window {
            return Err("Desktop registration lost".into());
        }
        SetPropW(window, READY, Some(HANDLE(window.0)))?;
    }
    Ok(())
}

pub fn run_desktop_view(with_services: bool) -> Result<()> {
    let parent = Supervisor::inherited().ok_or("Missing view supervisor")?;
    let host = parent.window().ok_or("Missing recovery window")?;
    let deadline = Instant::now() + Duration::from_secs(2);
    while !owns(host, std::process::id()) {
        if Instant::now() >= deadline {
            return Err("Desktop child not claimed".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if !parent.active_sign_in() || !available(host) {
        return Err("Desktop already owned".into());
    }
    super::verified::verify(&[], "shell32.dll", desktop_view::SHELL32)?;
    let pid = parent.pid;
    // The child must not obstruct Explorer recovery if the supervisor dies.
    std::thread::Builder::new()
        .name("desktop-owner".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(500));
                if !parent
                    .window()
                    .is_some_and(|window| owns(window, std::process::id()))
                {
                    record_message(LOG, "Desktop child lost supervisor ownership");
                    std::process::exit(1);
                }
            }
        })?;
    desktop_view::start(pid, with_services)
}

const START_TIMEOUT: Duration = Duration::from_secs(45);

enum Phase {
    Original,
    Replacing(Instant),
    Replaced,
    Stopping,
}

pub(super) struct DesktopView {
    host: HWND,
    child: Child,
    report: Report,
    phase: Phase,
    with_services: bool,
}

impl DesktopView {
    pub(super) fn start(host: HWND, with_services: bool) -> Option<Self> {
        Self::initial(host, with_services)
            .map_err(|error| record_message(LOG, &error.to_string()))
            .ok()
    }

    fn initial(host: HWND, with_services: bool) -> Result<Self> {
        // Before the dock starts, the caller needs a definite owner in order
        // to choose between the browser and a local controller.
        let mut view = Self::spawn(host, Phase::Original, with_services)?;
        let deadline = Instant::now() + START_TIMEOUT;
        while Instant::now() < deadline {
            if let Some(status) = view.child.try_wait()? {
                view.report.exit(
                    &view.child,
                    status,
                    Stage::Starting,
                    "shell.exit.desktop_starting",
                );
                return Err("Desktop child exited before readiness".into());
            }
            if let Some(tid) = view.thread() {
                view.report.ready(Stage::Running, tid);
                return Ok(view);
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        view.report.timeout(Stage::Starting, 0);
        Err("Timed out waiting for Windows desktop".into())
    }

    fn spawn(host: HWND, phase: Phase, with_services: bool) -> Result<Self> {
        if !available(host) || super::ending_session() {
            return Err("Desktop unavailable".into());
        }
        let mut command = Command::new(std::env::current_exe()?);
        super::attach(&mut command, false);
        let (argument, role) = if with_services {
            ("--desktop-view", Role::DesktopView)
        } else {
            ("--desktop-only", Role::DesktopOnly)
        };
        let stage = if matches!(phase, Phase::Original) {
            Stage::Starting
        } else {
            Stage::Replacing
        };
        command.arg(argument);
        let (child, report) = Report::spawn(command, role, stage)?;
        let view = Self {
            host,
            child,
            report,
            phase,
            with_services,
        };
        // SAFETY: The host outlives this child guard, including all error exits.
        unsafe {
            SetPropW(
                host,
                CHILD,
                Some(HANDLE(std::ptr::without_provenance_mut(
                    view.child.id() as usize
                ))),
            )?;
        }
        Ok(view)
    }

    fn log_exit(&self, status: std::process::ExitStatus) {
        let (stage, context) = match self.phase {
            Phase::Original => (Stage::Running, "shell.exit.desktop"),
            Phase::Replacing(_) => (Stage::Replacing, "shell.exit.replacement_starting"),
            Phase::Replaced => (Stage::Replaced, "shell.exit.replacement"),
            Phase::Stopping => (Stage::Timeout, "shell.exit.replacement_timeout"),
        };
        self.report.exit(&self.child, status, stage, context);
    }

    fn thread(&self) -> Option<u32> {
        let mut pid = 0;
        // SAFETY: Only address the registered shell in our retained child process.
        unsafe {
            let window = GetShellWindow();
            let tid = GetWindowThreadProcessId(window, Some(&raw mut pid));
            (tid != 0 && pid == self.child.id() && GetPropW(window, READY).0 == window.0)
                .then_some(tid)
        }
    }

    pub(super) fn original_ready(&self) -> bool {
        matches!(self.phase, Phase::Original) && self.thread().is_some()
    }

    // One observation per health tick. Keep the process handle and ownership
    // claim until exit is observed, even if a status query or termination fails.
    pub(super) fn maintain(&mut self) -> super::DesktopChange {
        use super::DesktopChange::{Lost, Recovered, Replacing, Unchanged};

        match self.child.try_wait() {
            Err(error) => {
                record_message(LOG, &format!("Desktop status unavailable: {error}"));
                return Unchanged;
            }
            Ok(Some(status)) => {
                self.log_exit(status);
                if matches!(self.phase, Phase::Original) {
                    match Self::spawn(
                        self.host,
                        Phase::Replacing(Instant::now()),
                        self.with_services,
                    ) {
                        Ok(next) => {
                            *self = next;
                            return Replacing;
                        }
                        Err(error) => record_message(LOG, &error.to_string()),
                    }
                }
                self.report.desktop_lost();
                return Lost;
            }
            Ok(None) => {}
        }
        if let Phase::Replacing(since) = self.phase {
            if let Some(tid) = self.thread() {
                self.phase = Phase::Replaced;
                self.report.ready(Stage::Replaced, tid);
                return Recovered;
            }
            if since.elapsed() >= START_TIMEOUT {
                self.report.timeout(Stage::Replacing, 0);
                self.phase = Phase::Stopping;
            }
        }
        if matches!(self.phase, Phase::Stopping)
            && let Err(error) = self.child.kill()
        {
            record_message(LOG, &format!("Stop replacement desktop: {error}"));
        }
        Unchanged
    }

    pub(super) fn stop(&mut self) -> bool {
        if matches!(self.child.try_wait(), Ok(None)) {
            if let Some(tid) = self.thread() {
                // SAFETY: Ask the child's desktop STA to leave its message loop.
                let _ = unsafe { PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)) };
                let until = Instant::now() + Duration::from_secs(4);
                while Instant::now() < until && matches!(self.child.try_wait(), Ok(None)) {
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
            if let Ok(Some(status)) = self.child.try_wait() {
                self.report.exit(
                    &self.child,
                    status,
                    Stage::Stopping,
                    "shell.exit.desktop_stopping",
                );
                return status.success() && matches!(self.phase, Phase::Original);
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        false
    }
}
impl Drop for DesktopView {
    fn drop(&mut self) {
        self.stop();
        if owns(self.host, self.child.id()) {
            // SAFETY: A replacement child may already own the registration.
            let _ = unsafe { RemovePropW(self.host, CHILD) };
        }
    }
}
