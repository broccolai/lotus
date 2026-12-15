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
    misses: u8,
    healthy: u8,
    stopping: Option<(Instant, Next)>,
}

impl Dock {
    fn start(executable: &Path, settings: bool, rehearsal: bool) -> Result<Self> {
        if lotus_windows::desktop::shell_present() {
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

pub(super) fn run(executable: &Path, rehearsal: bool) -> Result<End> {
    lotus_windows::dpi::enable_per_monitor_v2()?;
    let background = DesktopHost::create(rehearsal)?;
    let mut dock = Dock::start(executable, false, rehearsal)?;
    let mut failures = 0;
    let mut startup_pending = !rehearsal;
    loop {
        let action = background.next_action()?;
        if host::ending_session() || matches!(action, Action::SignOut) {
            return Ok(End::SignOut);
        }
        match action {
            Action::Files => launch("%USERPROFILE%"),
            Action::TaskManager => launch(r"%SystemRoot%\System32\Taskmgr.exe"),
            Action::Restart => dock.stop(Next::Restart { settings: false }),
            Action::RestartSettings(pid) if pid == dock.child.id() => {
                dock.stop(Next::Restart { settings: true });
            }
            Action::Return => dock.stop(Next::Quit),
            Action::Tick => {
                for completion in take_launch_completions() {
                    if let Err(error) = completion.result {
                        record_message("shell.launch", &error.to_string());
                    }
                }
                if host::another_desktop(dock.child.id()) {
                    dock.stop(Next::Quit);
                }
                if let Some((since, next)) = dock.stopping {
                    if dock.child.try_wait()?.is_none() && since.elapsed() < STOP_GRACE {
                        continue;
                    }
                    dock.terminate()?;
                    match next {
                        Next::Quit => return Ok(End::Return),
                        Next::Restart { settings } => {
                            dock = Dock::start(executable, settings, rehearsal)?;
                        }
                    }
                    continue;
                }
                if let Some(status) = dock.child.try_wait()? {
                    if status.success() {
                        return Ok(End::Return);
                    }
                } else if !dock.stalled() {
                    if startup_pending && dock.ready && dock.misses == 0 {
                        startup_pending = false;
                        host::launch_startup_apps();
                    }
                    if dock.healthy >= STABLE_PROBES {
                        failures = 0;
                    }
                    continue;
                }
                dock.terminate()?;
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
