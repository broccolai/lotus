//! Each replacement owns fresh readiness, probe counts and stop intent.
//! The retry budget and all sign-in effects belong to its supervisor.
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use lotus_windows::desktop::{dock_blocked, host};
use lotus_windows::diagnostics::child::{Report, Role, Stage};
use lotus_windows::diagnostics::record_error;
use lotus_windows::update::StartupAttempt;

use super::Result;

const STARTUP_PROBES: u8 = 30;
const UNRESPONSIVE_PROBES: u8 = 20;
const STABLE_PROBES: u8 = 120;
const STOP_GRACE: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
pub(super) enum Next {
    Quit,
    Restart { settings: bool },
}

enum Phase {
    Starting,
    Ready { published: bool },
    Stopping(Instant, Next),
}

pub(super) enum Poll {
    Waiting,
    Responsive { stable: bool },
    Stopped { next: Next, clean: bool },
    Failed,
}

pub(super) struct Dock {
    claim: host::DockClaim,
    child: Child,
    report: Report,
    phase: Phase,
    misses: u8,
    healthy: u8,
}

impl Dock {
    // Only the sibling from this release understands the preparation handshake.
    // The child cannot enter profile setup or create a window before release.
    pub(super) fn prepare(executable: &Path) -> Option<Self> {
        if dock_blocked()
            || host::ending_session()
            || lotus_windows::update::dock_payload(executable).ok()? != executable
        {
            return None;
        }
        let mut command = Command::new(executable);
        command
            .env_remove("LOTUS_VERIFY_SWAP")
            .arg("--prepare-graphics")
            .stdin(Stdio::piped());
        Self::spawn(command, false, false)
            .inspect_err(|e| record_error("startup.prepare_dock", e.as_ref()))
            .ok()
    }

    pub(super) fn restart(
        executable: &Path,
        settings: bool,
        rehearsal: bool,
        attempt: &mut Option<StartupAttempt>,
    ) -> Result<Self> {
        Self::start(executable, settings, rehearsal, attempt, None)
    }

    pub(super) fn start(
        executable: &Path,
        settings: bool,
        rehearsal: bool,
        attempt: &mut Option<StartupAttempt>,
        prepared: Option<Self>,
    ) -> Result<Self> {
        if dock_blocked() || host::ending_session() {
            return Err("A desktop appeared or sign-out began during startup".into());
        }
        let payload = if rehearsal {
            executable.to_owned()
        } else {
            lotus_windows::update::dock_payload(executable)?
        };
        if attempt
            .as_ref()
            .is_some_and(|a| !a.replacement_matches(&payload))
        {
            *attempt = None;
        }
        if let Some(mut dock) = prepared
            && payload == executable
            && dock
                .child
                .stdin
                .take()
                .is_some_and(|mut pipe| pipe.write_all(&[1]).is_ok())
        {
            return Ok(dock);
        }
        let mut command = Command::new(payload);
        command.env_remove("LOTUS_VERIFY_SWAP").stdin(Stdio::null());
        Self::spawn(command, settings, rehearsal)
    }

    pub(super) fn trial(payload: &Path, settings: bool) -> Result<Self> {
        let mut command = Command::new(payload);
        command.env("LOTUS_VERIFY_SWAP", "1").stdin(Stdio::null());
        Self::spawn(command, settings, false)
    }

    fn spawn(mut command: Command, settings: bool, rehearsal: bool) -> Result<Self> {
        if dock_blocked() || host::ending_session() {
            return Err("Desktop no longer available".into());
        }
        command.arg("--standalone-shell");
        host::attach(&mut command, rehearsal);
        if settings {
            command.arg("--open-settings");
        }
        command.stdout(Stdio::null()).stderr(Stdio::null());
        let (child, report) = Report::spawn(command, Role::Dock, Stage::Starting)?;
        let claim = host::DockClaim::publish(child.id()).inspect_err(|_| {
            host::close_dock(child.id());
        })?;
        Ok(Self {
            claim,
            child,
            report,
            phase: Phase::Starting,
            misses: 0,
            healthy: 0,
        })
    }

    pub(super) fn id(&self) -> u32 {
        self.child.id()
    }

    pub(super) fn failure(&self, consecutive: u8, retry: bool) {
        self.report.dock_failure(consecutive, retry);
    }

    pub(super) fn update_ready(&self, ready: bool) {
        self.claim.update_ready(ready && self.ready());
    }

    pub(super) fn ready(&self) -> bool {
        matches!(self.phase, Phase::Ready { published: true }) && self.misses == 0
    }

    pub(super) fn quitting(&self) -> bool {
        matches!(self.phase, Phase::Stopping(_, Next::Quit))
    }

    pub(super) fn stop(&mut self, next: Next) {
        if let Phase::Stopping(_, pending) = &mut self.phase {
            if matches!(next, Next::Quit)
                || (matches!(pending, Next::Restart { .. })
                    && matches!(next, Next::Restart { settings: true }))
            {
                *pending = next;
            }
            return;
        }
        self.phase = Phase::Stopping(Instant::now(), next);
        host::close_dock(self.id());
    }

    // A window message is public. A stale or repeated hint cannot consume
    // a failure allowance, advance the healthy count or revive a stopping dock.
    pub(super) fn first_frame(&mut self, pid: u32) -> bool {
        if pid != self.id()
            || !matches!(self.phase, Phase::Starting)
            || host::another_desktop(pid)
            || !host::responsive(pid)
        {
            return false;
        }
        self.confirm_ready();
        true
    }

    fn confirm_ready(&mut self) {
        if matches!(self.phase, Phase::Starting) {
            self.report.ready(Stage::Running, 0);
        }
        // A failed property publication is retried independently of first frame.
        if !matches!(self.phase, Phase::Ready { published: true }) {
            let result = self.claim.confirm_ready();
            self.phase = Phase::Ready {
                published: result.is_ok(),
            };
            if let Err(error) = result {
                record_error("shell.dock_readiness", &error);
            }
        }
        self.misses = 0;
    }

    pub(super) fn poll(&mut self) -> Result<Poll> {
        let exited = self.child.try_wait()?;
        if let Some(status) = exited {
            let (stage, context) = match self.phase {
                Phase::Starting => (Stage::Starting, "shell.exit.dock_starting"),
                Phase::Ready { .. } => (Stage::Running, "shell.exit.dock_running"),
                Phase::Stopping(..) => (Stage::Stopping, "shell.exit.dock_stopping"),
            };
            self.report.exit(&self.child, status, stage, context);
        }
        if let Phase::Stopping(since, next) = self.phase {
            if exited.is_none() {
                if since.elapsed() < STOP_GRACE {
                    return Ok(Poll::Waiting);
                }
                self.report.timeout(Stage::Stopping, 0);
                self.terminate()?;
            }
            return Ok(Poll::Stopped {
                next,
                clean: exited.is_some_and(|status| status.success()),
            });
        }
        if let Some(status) = exited {
            return Ok(if status.success() {
                Poll::Stopped {
                    next: Next::Quit,
                    clean: true,
                }
            } else {
                Poll::Failed
            });
        }

        // Count actual probes. Time asleep or inside a desktop menu must not
        // turn one timeout into an immediate forced restart.
        if !host::responsive(self.id()) {
            self.healthy = 0;
            self.misses += 1;
            let limit = if matches!(self.phase, Phase::Ready { .. }) {
                UNRESPONSIVE_PROBES
            } else {
                STARTUP_PROBES
            };
            if self.misses < limit {
                return Ok(Poll::Waiting);
            }
            self.report.timeout(
                if matches!(self.phase, Phase::Starting) {
                    Stage::Starting
                } else {
                    Stage::Running
                },
                limit,
            );
            self.terminate()?;
            return Ok(Poll::Failed);
        }

        self.confirm_ready();
        self.healthy = self.healthy.saturating_add(1);
        Ok(Poll::Responsive {
            stable: self.healthy >= STABLE_PROBES,
        })
    }

    pub(super) fn terminate(&mut self) -> Result<()> {
        // Only terminate the child represented by our process handle.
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
