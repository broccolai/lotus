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

pub(super) fn marked(window: HWND) -> bool {
    // SAFETY: The marker is scoped to this registered desktop window.
    !window.is_invalid() && unsafe { GetPropW(window, READY) }.0 == window.0
}

fn available(host: HWND) -> bool {
    !super::desktop_present() && !super::another_tray(super::claimed_dock(host))
}

pub(super) fn ready(window: HWND) -> Result<()> {
    // SAFETY: Publish only on our own registered desktop. The browser STA
    // owns the window while the controller reports readiness.
    unsafe {
        let mut pid = 0;
        let browser = GetWindowThreadProcessId(window, Some(&raw mut pid));
        if browser == 0 || pid != std::process::id() || GetShellWindow() != window {
            return Err("Desktop registration lost".into());
        }
        SetPropW(window, READY, Some(HANDLE(window.0)))?;
        // With services the callback runs on the separate controller STA.
        // Without them the browser itself publishes readiness.
        let publisher = windows::Win32::System::Threading::GetCurrentThreadId();
        crate::diagnostics::record_diagnostic(
            LOG,
            &format!("browser_tid={browser} ready_tid={publisher}"),
        );
    }
    Ok(())
}

pub fn run_desktop_view(with_services: bool) -> Result<()> {
    let parent = Supervisor::inherited().ok_or("Missing view supervisor")?;
    let host = parent.window().ok_or("Missing recovery window")?;
    let deadline = Instant::now() + Duration::from_secs(2);
    // A restarted dock can create its tray between spawn and publication.
    // Wait within the existing claim deadline. Never admit an unknown tray.
    while !owns(host, std::process::id()) || !available(host) {
        if Instant::now() >= deadline || super::ending_session() {
            return Err("Desktop child not claimed".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if !parent.active_sign_in() || super::ending_session() {
        return Err("Desktop already owned".into());
    }
    let api = super::verified::desktop::DesktopApi::resolve()?;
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
    desktop_view::start(&api, pid, with_services)
}

const START_TIMEOUT: Duration = Duration::from_secs(45);

enum Phase {
    Original,
    Replacing(Instant),
    Replaced,
    Delayed,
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
    pub(super) fn start(
        host: HWND,
        with_services: bool,
        preparing: impl FnOnce(),
    ) -> Option<Self> {
        Self::initial(host, with_services, preparing)
            .map_err(|error| record_message(LOG, &error.to_string()))
            .ok()
    }

    fn initial(host: HWND, with_services: bool, preparing: impl FnOnce()) -> Result<Self> {
        let mut view = Self::spawn(host, Phase::Original, with_services)?;
        let started = Instant::now();
        let deadline = started + START_TIMEOUT;
        preparing();
        while Instant::now() < deadline {
            if let Some(status) = view.child.try_wait()? {
                if status.code()
                    == Some(
                        windows::Win32::UI::Shell::IMSC_E_SHELL_COMPONENT_STARTUP_FAILURE.0,
                    )
                {
                    record_message(
                        LOG,
                        "Windows shell component failed during desktop startup (0x80270233)",
                    );
                }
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
            // Minimize the gap between the controller becoming ready and
            // releasing the dock. Back off on unusually slow sign-ins.
            let interval = if started.elapsed() < Duration::from_secs(1) {
                8
            } else {
                40
            };
            std::thread::sleep(Duration::from_millis(interval));
        }
        view.report.timeout(Stage::Starting, 0);
        // A live STA may be inside Shell32. Keep its claim and let the dock
        // start, without starting a competing controller or renewing consent.
        view.phase = Phase::Delayed;
        Ok(view)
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
            Phase::Delayed => (Stage::Timeout, "shell.exit.desktop_timeout"),
            Phase::Stopping => (Stage::Stopping, "shell.exit.desktop_stopping"),
        };
        self.report.exit(&self.child, status, stage, context);
    }

    fn thread(&self) -> Option<u32> {
        let mut pid = 0;
        // SAFETY: Only address the registered shell in our retained child process.
        unsafe {
            let window = GetShellWindow();
            let tid = GetWindowThreadProcessId(window, Some(&raw mut pid));
            (tid != 0 && pid == self.child.id() && marked(window)).then_some(tid)
        }
    }

    pub(super) fn original_ready(&self) -> bool {
        matches!(self.phase, Phase::Original) && self.thread().is_some()
    }

    // One observation per health tick. Keep the process handle and ownership
    // claim until exit is observed, even if a status query fails.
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
        if let Phase::Replacing(since) = self.phase
            && since.elapsed() >= START_TIMEOUT
        {
            self.report.timeout(Stage::Replacing, 0);
            self.phase = Phase::Delayed;
        }
        // Late readiness can restore services, never the original grant.
        if matches!(self.phase, Phase::Replacing(_) | Phase::Delayed)
            && let Some(tid) = self.thread()
        {
            self.phase = Phase::Replaced;
            self.report.ready(Stage::Replaced, tid);
            return Recovered;
        }
        Unchanged
    }

    pub(super) fn stop(&mut self) -> bool {
        if matches!(self.phase, Phase::Stopping)
            || !matches!(self.child.try_wait(), Ok(None))
        {
            return false;
        }
        let original = matches!(self.phase, Phase::Original);
        self.phase = Phase::Stopping;
        let Some(tid) = self.thread() else {
            return false;
        };
        // SAFETY: Ask the child's desktop STA to leave its message loop.
        if unsafe { PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_err() {
            return false;
        }
        let until = Instant::now() + Duration::from_secs(4);
        while Instant::now() < until {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    self.log_exit(status);
                    return original && status.success();
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(_) => return false,
            }
        }
        self.report.timeout(Stage::Stopping, 0);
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
