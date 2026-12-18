use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use lotus_windows::activation::{launch_target, take_launch_completions};
use lotus_windows::desktop::host::{self, Action, DesktopHost};
use lotus_windows::diagnostics::record_message;

use super::Result;

const STARTUP_PROBES: u8 = 30;
const UNRESPONSIVE_PROBES: u8 = 20;
const STOP_GRACE: Duration = Duration::from_secs(5);
const STABLE_PROBES: u8 = 120;

pub(super) enum End {
    Return,
    SignOut,
}

#[derive(Clone, Copy)]
enum Next {
    Quit,
    Restart { settings: bool },
}

struct Dock {
    child: Child,
    ready: bool,
    confirmed_ready: bool,
    misses: u8,
    healthy: u8,
    stopping: Option<(Instant, Next)>,
}

impl Dock {
    fn start(executable: &Path, settings: bool, rehearsal: bool) -> Result<Self> {
        if lotus_windows::desktop::dock_blocked() {
            return Err("A desktop appeared during startup".into());
        }
        let mut command = Command::new(executable);
        command.arg("--standalone-shell");
        host::attach(&mut command, rehearsal);
        if settings {
            command.arg("--open-settings");
        }
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        record_message("shell.dock", &format!("Started PID {}", child.id()));
        Ok(Self {
            child,
            ready: false,
            confirmed_ready: false,
            misses: 0,
            healthy: 0,
            stopping: None,
        })
    }

    fn stop(&mut self, next: Next) {
        if let Some((_, pending)) = &mut self.stopping {
            if matches!(next, Next::Quit) {
                *pending = next;
            }
            return;
        }
        self.stopping = Some((Instant::now(), next));
        host::close_dock(self.child.id());
    }

    // Count actual probes. Time asleep or inside a desktop menu must not
    // turn a single timeout into an immediate forced restart.
    fn stalled(&mut self) -> bool {
        if host::responsive(self.child.id()) {
            self.ready = true;
            if !self.confirmed_ready {
                match host::confirm_dock_ready(self.child.id()) {
                    Ok(()) => self.confirmed_ready = true,
                    Err(error) => {
                        lotus_windows::diagnostics::record_error(
                            "shell.dock_readiness",
                            &error,
                        );
                    }
                }
            }
            self.misses = 0;
            self.healthy = self.healthy.saturating_add(1);
            return false;
        }
        self.healthy = 0;
        self.misses = self.misses.saturating_add(1);
        let limit = if self.ready {
            UNRESPONSIVE_PROBES
        } else {
            STARTUP_PROBES
        };
        self.misses >= limit
    }

    fn terminate(&mut self) -> Result<()> {
        // Only ever terminate the exact child represented by our process handle.
        if self.child.try_wait()?.is_none() {
            self.child.kill()?;
            self.child.wait()?;
        }
        Ok(())
    }
}

impl Drop for Dock {
    fn drop(&mut self) {
        if !host::ending_session() {
            let _ = self.terminate();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Rehearsal,
    Once,
    Daily,
    NativeTrial,
    NativeDaily,
}

struct NativeSession {
    enabled: bool,
    renew: bool,
    check: ServiceCheck,
    controller: Option<host::NativeTrial>,
}

impl NativeSession {
    fn new(mode: Mode) -> Self {
        Self {
            enabled: matches!(mode, Mode::NativeTrial | Mode::NativeDaily),
            renew: mode == Mode::NativeDaily,
            controller: None,
            check: ServiceCheck::Waiting,
        }
    }

    fn start(&mut self, dock: &Dock, mode: Mode) {
        if !self.enabled || self.controller.is_some() {
            return;
        }
        lotus_windows::diagnostics::record_diagnostic(
            "shell.native_trial",
            if mode == Mode::NativeDaily {
                "Starting recurring limited services"
            } else {
                "Consumed one-sign-in request"
            },
        );
        match host::NativeTrial::begin(dock.child.id()) {
            Ok(active) => self.controller = Some(active),
            Err(error) => record_message("shell.native_trial", &error.to_string()),
        }
    }

    fn tick(
        &mut self,
        dock: &Dock,
        probe: &mut host::SessionProbe,
        material: &mut super::material::Experiment,
    ) {
        if !self.enabled || !dock.ready {
            return;
        }
        if let Some(active) = self.controller.as_ref().filter(|active| !active.finished()) {
            if let Err(error) = self.check.poll(active) {
                record_message("shell.native_trial", &error.to_string());
                self.check = ServiceCheck::Disabled;
            }
        } else {
            *self = Self::new(Mode::Daily);
            if probe.missing_policy() && !host::another_desktop(dock.child.id()) {
                material.start(probe);
            }
        }
    }

    fn finish(self) {
        let passed = matches!(self.check, ServiceCheck::Passed);
        drop(self.check);
        let stopped = self.controller.is_some_and(host::NativeTrial::shutdown);
        if self.renew
            && passed
            && stopped
            && let Err(error) = super::permission::renew_native_daily()
        {
            record_message("shell.native_daily", &error.to_string());
        }
    }
}

// One external check per confirmed Start, including diagnostic trials.
enum ServiceCheck {
    Waiting,
    Checking(Child, Instant),
    Passed,
    Disabled,
}

impl ServiceCheck {
    fn poll(&mut self, active: &host::NativeTrial) -> std::io::Result<()> {
        match self {
            Self::Waiting if active.take_started() => {
                let child = Command::new(std::env::current_exe()?)
                    .arg("--check-native-services")
                    .spawn()?;
                *self = Self::Checking(child, Instant::now());
            }
            Self::Checking(child, started) => {
                if let Some(status) = child.try_wait()? {
                    if !status.success() {
                        return Err(std::io::Error::other("Native service check failed"));
                    }
                    *self = Self::Passed;
                } else if started.elapsed() >= Duration::from_secs(30) {
                    return Err(std::io::Error::other("Native service check timed out"));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl Drop for ServiceCheck {
    fn drop(&mut self) {
        if let Self::Checking(child, _) = self {
            let _ = child.kill();
        }
    }
}

pub(super) fn run(executable: &Path, mode: Mode) -> Result<End> {
    let rehearsal = mode == Mode::Rehearsal;
    lotus_windows::dpi::enable_per_monitor_v2()?;
    let mut probe = (!rehearsal).then(host::SessionProbe::begin);
    let controller = (mode == Mode::NativeDaily)
        .then(host::NativeTrial::begin_desktop)
        .transpose()?;
    let background = DesktopHost::create(rehearsal)?;
    let mut material = super::material::Experiment::default();
    // Reverse drop order keeps the desktop owner alive through controller
    // shutdown, including every early return through the error paths.
    let mut native = NativeSession::new(mode);
    native.controller = controller;
    if let Some(probe) = &mut probe {
        probe.sample("desktop-created");
        // Start once per real sign-in. The helper checks again before activation.
        // Keep dock startup independent of component availability or latency.
        if !native.enabled
            && probe.missing_policy()
            && !lotus_windows::desktop::dock_blocked()
        {
            material.start(probe);
        }
    }
    let mut dock = Dock::start(executable, false, rehearsal)?;
    let mut failures = 0;
    let mut startup_pending = !rehearsal;
    loop {
        let action = background.next_action()?;
        if host::ending_session() || matches!(action, Action::SignOut) {
            native.finish();
            return Ok(End::SignOut);
        }
        match action {
            Action::Files => launch("%USERPROFILE%"),
            Action::TaskManager => launch(r"%SystemRoot%\System32\Taskmgr.exe"),
            Action::Restart => dock.stop(Next::Restart { settings: false }),
            Action::RestartSettings(pid) if pid == dock.child.id() => {
                dock.stop(Next::Restart { settings: true });
            }
            Action::Material(enable) => {
                if let Some(probe) = &mut probe {
                    if enable
                        && !native.enabled
                        && dock.ready
                        && dock.stopping.is_none()
                        && !host::another_desktop(dock.child.id())
                    {
                        material.start(probe);
                    } else if !enable {
                        material.stop(probe);
                    }
                }
            }
            Action::MaterialReady(pid) => {
                if let Some(probe) = &mut probe {
                    material.ready(pid, probe);
                }
            }
            Action::Return => dock.stop(Next::Quit),
            Action::Tick => {
                if let Some(probe) = &mut probe {
                    probe.tick(dock.ready);
                    material.poll(probe);
                    native.tick(&dock, probe, &mut material);
                }
                for completion in take_launch_completions() {
                    if let Err(error) = completion.result {
                        record_message("shell.launch", &error.to_string());
                    }
                }
                if host::another_desktop(dock.child.id()) {
                    native.renew = false;
                    dock.stop(Next::Quit);
                }
                if let Some((since, next)) = dock.stopping {
                    if dock.child.try_wait()?.is_none() && since.elapsed() < STOP_GRACE {
                        continue;
                    }
                    dock.terminate()?;
                    match next {
                        Next::Quit => {
                            native.finish();
                            return Ok(End::Return);
                        }
                        Next::Restart { settings } => {
                            dock = Dock::start(executable, settings, rehearsal)?;
                        }
                    }
                    continue;
                }
                if let Some(status) = dock.child.try_wait()? {
                    if status.success() {
                        native.finish();
                        return Ok(End::Return);
                    }
                } else if !dock.stalled() {
                    if startup_pending && dock.ready && dock.misses == 0 {
                        if mode == Mode::Daily || native.enabled {
                            super::permission::confirm_daily()?;
                        }
                        startup_pending = false;
                        native.start(&dock, mode);
                        host::launch_startup_apps();
                    }
                    if dock.healthy >= STABLE_PROBES {
                        failures = 0;
                    }
                    continue;
                }
                dock.terminate()?;
                native.renew = false;
                failures += 1;
                if failures > 2 {
                    return Err("Stopped after three consecutive dock failures".into());
                }
                record_message("shell.recovery", "Retrying dock after failure");
                dock = Dock::start(executable, false, rehearsal)?;
            }
            Action::RestartSettings(_) | Action::SignOut => {}
        }
    }
}

fn launch(target: &str) {
    if let Err(error) = launch_target(target, None) {
        record_message("shell.launch", &error.to_string());
    }
}
