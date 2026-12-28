//! Sign-in effects outlive the dock. A responsive frame confirms ordinary
//! sign-in once. Confirm recurring services after a successful live check.
mod service_check;

use std::time::Instant;

use lotus_windows::desktop::host::{
    self, DesktopHost, DesktopMode, NativeController, SessionProbe,
};
use lotus_windows::diagnostics::{record_diagnostic, record_message};
use lotus_windows::system::dialog::show_unowned_error;
use service_check::ServiceCheck;

use super::Result;
use super::material::Experiment;
use super::permission::{Mode, Native, Pending};

const LOG: &str = "shell.native_trial";

struct Startup {
    daily: Option<Pending>,
    started: Instant,
    desktop_created: Instant,
}

enum Controller {
    DesktopChild,
    Local(NativeController),
}

enum Services {
    Material(Experiment),
    AwaitingTrial,
    WaitingForDesktop,
    // Fields drop in order on errors too. Stop the external client before its server.
    Active {
        check: ServiceCheck,
        controller: Controller,
        renewal: Option<Pending>,
    },
}

impl Services {
    fn active(controller: Controller, renewal: Option<Pending>) -> Self {
        Self::Active {
            check: ServiceCheck::Waiting,
            controller,
            renewal,
        }
    }
}

pub(super) struct Session {
    startup: Option<Startup>,
    services: Services,
    probe: SessionProbe,
    requires_services: bool,
    warn_on_degradation: bool,
}

impl Session {
    pub(super) fn begin(
        mode: Mode,
        attempt: &mut Option<lotus_windows::update::StartupAttempt>,
        prepare_dock: impl FnOnce(),
    ) -> Result<(DesktopHost, Option<Self>)> {
        let warn_on_degradation = matches!(mode, Mode::Full(..));
        let (daily, native) = match mode {
            Mode::Rehearsal => {
                return Ok((DesktopHost::create(DesktopMode::Rehearsal)?, None));
            }
            Mode::Once => (None, Native::Off),
            Mode::Daily(grant, native) => (Some(grant), native),
            Mode::Full(grant, native) => (Some(grant), Native::Recurring(native)),
        };
        let requires_services = matches!(native, Native::Recurring(_) | Native::Trial);
        let mut failed = || {
            if let Some(token) = attempt.take() {
                let result = if let Some(grant) = &daily {
                    grant.failed_startup(token)
                } else {
                    token.exhausted().map_err(Into::into)
                };
                if let Err(e) = result {
                    record_message("update.rollback_failure", &e.to_string());
                }
            }
        };
        let mode = match native {
            Native::Recurring(_) => DesktopMode::Windows,
            Native::DesktopOnly => DesktopMode::BrowserOnly,
            Native::Off | Native::Trial => DesktopMode::Wallpaper,
        };
        let started = Instant::now();
        let desktop = DesktopHost::create_with_browser(mode, prepare_dock)
            .inspect_err(|_| failed())?;
        let desktop_created = Instant::now();
        let probe = SessionProbe::begin();
        let (services, mode_name) = match native {
            Native::DesktopOnly if desktop.has_desktop_view() => (
                Services::Material(Experiment::default()),
                "Browser without controller",
            ),
            Native::Off | Native::DesktopOnly => {
                (Services::Material(Experiment::default()), "Wallpaper")
            }
            Native::Trial => (Services::AwaitingTrial, "One-use native trial"),
            // Shell32 gets first claim. Start a local controller only if the
            // desktop child could not establish ownership.
            Native::Recurring(grant) if desktop.has_desktop_view() => (
                Services::active(Controller::DesktopChild, Some(grant)),
                "Recurring browser",
            ),
            Native::Recurring(grant) => (
                Services::active(
                    Controller::Local(
                        NativeController::begin_desktop().inspect_err(|_| failed())?,
                    ),
                    Some(grant),
                ),
                "Recurring local controller",
            ),
        };
        record_diagnostic("shell.mode", mode_name);
        let mut session = Self {
            startup: Some(Startup {
                daily,
                started,
                desktop_created,
            }),
            services,
            probe,
            warn_on_degradation,
            requires_services,
        };
        if desktop.has_desktop_view()
            && !desktop.original_desktop_ready()
            && matches!(session.services, Services::Active { .. })
        {
            session.decline("desktop-start");
            session.services = Services::WaitingForDesktop;
        }
        session.probe.sample("desktop-created");
        if session.probe.missing_policy() && !lotus_windows::desktop::dock_blocked() {
            session.material(true);
        }
        Ok((desktop, Some(session)))
    }

    pub(super) fn update_ready(&self) -> bool {
        self.startup.is_none()
            && (!self.requires_services
                || matches!(
                    self.services,
                    Services::Active {
                        check: ServiceCheck::Passed,
                        ..
                    }
                ))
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

    pub(super) fn failed_startup(
        &self,
        attempt: lotus_windows::update::StartupAttempt,
    ) -> Result<()> {
        if let Some(startup) = &self.startup {
            if let Some(daily) = &startup.daily {
                daily.failed_startup(attempt)?;
            } else {
                // One-use permission was already consumed at launch.
                attempt.exhausted()?;
            }
        }
        Ok(())
    }

    pub(super) fn first_frame(&mut self, pid: u32) -> Result<()> {
        let Some(startup) = self.startup.take() else {
            return Ok(());
        };
        let responsive = Instant::now();
        let daily = startup.daily.is_some();
        if let Some(grant) = startup.daily {
            grant.restore()?;
        }
        let signalled = host::finish_desktop_switch();
        // Measure readiness boundaries, never infer when the wallpaper became visible.
        record_diagnostic(
            "shell.startup",
            &format!(
                "desktop_ms={} responsive_ms={} handoff_ms={} handoff_signalled={}",
                (startup.desktop_created - startup.started).as_millis(),
                (responsive - startup.started).as_millis(),
                startup.started.elapsed().as_millis(),
                u8::from(signalled),
            ),
        );
        if matches!(self.services, Services::AwaitingTrial) {
            record_diagnostic(LOG, "Consumed one-sign-in request");
            match NativeController::begin_trial(pid) {
                Ok(controller) => {
                    self.services = Services::active(Controller::Local(controller), None);
                }
                Err(error) => self.fallback(&error.to_string()),
            }
        }
        host::launch_startup_apps(daily);
        Ok(())
    }

    fn fallback(&mut self, reason: &str) {
        record_message(LOG, reason);
        self.decline("controller");
        self.warn_degraded();
        self.services = Services::Material(Experiment::default());
        if self.probe.missing_policy() {
            self.material(true);
        }
    }

    fn warn_degraded(&mut self) {
        if !std::mem::take(&mut self.warn_on_degradation) || host::ending_session() {
            return;
        }
        // A modal prompt on the supervisor thread would stall dock monitoring
        // and desktop recovery until the user dismissed it.
        if let Err(error) = std::thread::Builder::new().spawn(|| {
            show_unowned_error(
                "Lotus desktop",
                "Lotus could not confirm full desktop services. Snap and screenshots may be unavailable.\n\nWhen you are ready, open Lotus desktop choice to restore Windows, then open Setup again.",
            );
        }) {
            record_message("shell.native_daily", &error.to_string());
        }
    }

    pub(super) fn desktop_changed(&mut self, change: host::DesktopChange) {
        // A browser-only child can be replaced independently. It never
        // owns a controller or a native service check.
        if matches!(self.services, Services::Material(_)) {
            return;
        }
        match change {
            host::DesktopChange::Unchanged => {}
            host::DesktopChange::Replacing => {
                // Drop the old probe and its pending grant together. A replacement
                // cannot inherit a check or renew permission for its predecessor.
                self.decline("replacement");
                self.services = Services::WaitingForDesktop;
            }
            host::DesktopChange::Recovered => {
                self.services = Services::active(Controller::DesktopChild, None);
            }
            host::DesktopChange::Lost => self.fallback("Desktop services unavailable"),
        }
    }

    pub(super) fn disqualify_native(&mut self) {
        self.decline("ownership-or-dock");
    }

    fn decline(&mut self, reason: &'static str) {
        if let Services::Active { renewal, .. } = &mut self.services
            && let Some(grant) = renewal.take()
        {
            record_diagnostic("shell.native_daily", reason);
            grant.decline(reason);
            self.warn_degraded();
        }
    }

    pub(super) fn tick(&mut self) {
        let started = self.startup.is_none();
        self.probe.tick(started);
        match &mut self.services {
            Services::Material(helper) => helper.poll(&mut self.probe),
            Services::AwaitingTrial | Services::WaitingForDesktop => {}
            Services::Active {
                check,
                controller,
                renewal,
            } => {
                if let Controller::Local(local) = controller
                    && local.finished()
                {
                    self.fallback("Native controller exited unexpectedly");
                    return;
                }
                if started && let Err(error) = check.poll(controller) {
                    record_message(LOG, &error.to_string());
                    *check = ServiceCheck::Failed;
                    if let Some(grant) = renewal.take() {
                        grant.decline("service-check");
                    }
                    self.warn_degraded();
                }
            }
        }
    }

    // Windows can end the desktop child before the supervisor during logoff.
    // Commit a healthy sign-in now, while both owners are still observable.
    pub(super) fn confirm_native(&mut self, desktop: &DesktopHost) {
        let Services::Active {
            check: ServiceCheck::Passed,
            controller,
            renewal,
        } = &mut self.services
        else {
            return;
        };
        if renewal.is_none() {
            return;
        }
        if matches!(controller, Controller::DesktopChild)
            && !desktop.original_desktop_ready()
        {
            self.disqualify_native();
            return;
        }
        if let Some(grant) = renewal.take()
            && let Err(error) = grant.restore()
        {
            record_message("shell.native_daily", &error.to_string());
            self.warn_degraded();
        }
    }

    pub(super) fn finish(self, desktop: &mut DesktopHost) {
        let Services::Active {
            check,
            controller,
            renewal,
        } = self.services
        else {
            return;
        };
        let passed = check.finish();
        let stopped = match controller {
            Controller::DesktopChild => desktop.stop_desktop_view(),
            Controller::Local(local) => local.shutdown(),
        };
        if let Some(grant) = renewal {
            if stopped && passed {
                if let Err(error) = grant.restore() {
                    record_message("shell.native_daily", &error.to_string());
                }
            } else {
                grant.decline(if passed {
                    "shutdown"
                } else {
                    "incomplete-check"
                });
                record_diagnostic(
                    "shell.native_daily",
                    &format!("Not confirmed before exit: check={passed} stopped={stopped}"),
                );
            }
        }
    }
}
