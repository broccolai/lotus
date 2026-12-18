//! Sign-in effects outlive the dock. A responsive frame confirms ordinary
//! sign-in once. Only a checked, cleanly stopped controller can renew native mode.
use std::io;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use lotus_windows::desktop::host::{self, NativeTrial, SessionProbe};
use lotus_windows::diagnostics::{record_diagnostic, record_message};

use super::Result;
use super::material::Experiment;
use super::permission::{Mode, Native, Pending};

const LOG: &str = "shell.native_trial";

enum Startup {
    Once,
    Daily(Pending),
    Complete,
}

enum Services {
    Material(Experiment),
    AwaitingTrial,
    // Fields drop in order on errors too. Stop the external client before its server.
    Active {
        check: ServiceCheck,
        controller: Option<NativeTrial>,
        renewal: Option<Pending>,
    },
}

pub(super) struct Session {
    startup: Startup,
    services: Services,
    probe: SessionProbe,
}

impl Session {
    pub(super) fn begin(mode: Mode, browser: bool) -> Result<Option<Self>> {
        let (startup, native) = match mode {
            Mode::Rehearsal => return Ok(None),
            Mode::Once => (Startup::Once, Native::Off),
            Mode::Daily(grant, native) => (Startup::Daily(grant), native),
        };
        let probe = SessionProbe::begin();
        let services = match native {
            Native::Off => Services::Material(Experiment::default()),
            Native::Trial => Services::AwaitingTrial,
            // This STA owns the shell window. If startup cannot establish its
            // ownership, unwind to Explorer before creating another desktop.
            Native::Recurring(grant) => Services::Active {
                check: ServiceCheck::Waiting,
                controller: if browser {
                    None
                } else {
                    Some(NativeTrial::begin_desktop()?)
                },
                renewal: Some(grant),
            },
        };
        Ok(Some(Self {
            startup,
            services,
            probe,
        }))
    }

    pub(super) fn desktop_created(&mut self) {
        self.probe.sample("desktop-created");
        if self.probe.missing_policy() && !lotus_windows::desktop::dock_blocked() {
            self.material(true);
        }
    }

    pub(super) fn material(&mut self, enable: bool) {
        if let Services::Material(helper) = &mut self.services {
            if enable {
                helper.start(&mut self.probe);
            } else {
                helper.stop(&mut self.probe);
            }
        }
    }

    pub(super) fn material_ready(&mut self, pid: u32) {
        if let Services::Material(helper) = &mut self.services {
            helper.ready(pid, &mut self.probe);
        }
    }

    pub(super) fn first_frame(&mut self, pid: u32) -> Result<()> {
        match std::mem::replace(&mut self.startup, Startup::Complete) {
            Startup::Complete => return Ok(()),
            Startup::Daily(grant) => grant.restore()?,
            Startup::Once => {}
        }
        if matches!(self.services, Services::AwaitingTrial) {
            record_diagnostic(LOG, "Consumed one-sign-in request");
            match NativeTrial::begin(pid) {
                Ok(controller) => {
                    self.services = Services::Active {
                        check: ServiceCheck::Waiting,
                        controller: Some(controller),
                        renewal: None,
                    };
                }
                Err(error) => self.fallback(&error.to_string()),
            }
        }
        host::launch_startup_apps();
        Ok(())
    }

    fn fallback(&mut self, reason: &str) {
        record_message(LOG, reason);
        self.services = Services::Material(Experiment::default());
        if self.probe.missing_policy() {
            self.material(true);
        }
    }

    pub(super) fn disqualify_native(&mut self) {
        if let Services::Active { renewal, .. } = &mut self.services {
            *renewal = None;
        }
    }

    pub(super) fn tick(&mut self) {
        let started = matches!(self.startup, Startup::Complete);
        self.probe.tick(started);
        match &mut self.services {
            Services::Material(helper) => helper.poll(&mut self.probe),
            Services::AwaitingTrial => {}
            Services::Active {
                check,
                controller,
                renewal,
            } => {
                if controller.as_ref().is_some_and(NativeTrial::finished) {
                    self.fallback("Native controller exited unexpectedly");
                } else if started && let Err(error) = check.poll(controller.as_ref()) {
                    record_message(LOG, &error.to_string());
                    *check = ServiceCheck::Failed;
                    *renewal = None;
                }
            }
        }
    }

    pub(super) fn finish(self, desktop: &mut host::DesktopHost) {
        let Services::Active {
            mut check,
            controller,
            renewal,
        } = self.services
        else {
            return;
        };
        // Sign-out can beat the next timer after the probe exited. Never
        // start a new check or wait for an unfinished one on shutdown.
        if let Err(error) = check.collect() {
            record_message(LOG, &error.to_string());
        }
        let passed = matches!(check, ServiceCheck::Passed);
        drop(check);

        let stopped =
            controller.map_or_else(|| desktop.stop_desktop_view(), NativeTrial::shutdown);
        if stopped
            && passed
            && let Some(grant) = renewal
            && let Err(error) = grant.restore()
        {
            record_message("shell.native_daily", &error.to_string());
        }
    }
}

// One external check per successful Start, even across dock restarts.
enum ServiceCheck {
    Waiting,
    Checking(Child, Instant),
    Passed,
    Failed,
}

impl ServiceCheck {
    fn poll(&mut self, controller: Option<&NativeTrial>) -> io::Result<()> {
        if matches!(self, Self::Waiting) && controller.is_none_or(NativeTrial::take_started)
        {
            let child = Command::new(std::env::current_exe()?)
                .arg("--check-native-services")
                .spawn()?;
            *self = Self::Checking(child, Instant::now());
        }
        self.collect()
    }

    fn collect(&mut self) -> io::Result<()> {
        if let Self::Checking(child, started) = self {
            if started.elapsed() >= Duration::from_secs(30) {
                return Err(io::Error::other("Native service check timed out"));
            }
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    return Err(io::Error::other("Native service check failed"));
                }
                *self = Self::Passed;
            }
        }
        Ok(())
    }
}

impl Drop for ServiceCheck {
    fn drop(&mut self) {
        if let Self::Checking(child, _) = self
            && !matches!(child.try_wait(), Ok(Some(_)))
            && let Err(error) = child.kill()
        {
            record_message(LOG, &error.to_string());
        }
    }
}
