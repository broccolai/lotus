use lotus_core::session::SessionProfile;
use lotus_windows::desktop::host::Supervisor;
use lotus_windows::system::startup::StartupMode;
use lotus_windows::window::interaction::request_exit;

use crate::error::RestartError;

pub(super) struct Session {
    pub(super) profile: SessionProfile,
    supervisor: Option<Supervisor>,
}

impl Session {
    pub(super) fn new(profile: SessionProfile, supervisor: Option<Supervisor>) -> Self {
        Self {
            profile,
            supervisor,
        }
    }

    pub(super) const fn mode(&self) -> StartupMode {
        match self.profile {
            SessionProfile::Preview => StartupMode::Preview,
            SessionProfile::Rehearsal | SessionProfile::SignIn => {
                StartupMode::StandaloneShell
            }
        }
    }

    pub(super) fn has_attached_supervisor(&self) -> bool {
        self.supervisor
            .as_ref()
            .is_some_and(Supervisor::is_attached)
    }

    pub(super) fn supervisor_lost(&mut self) -> bool {
        self.supervisor.as_mut().is_some_and(Supervisor::lost)
    }

    pub(super) fn confirmed_sign_in_ready(&self) -> bool {
        self.supervisor
            .as_ref()
            .is_some_and(Supervisor::confirmed_sign_in_ready)
    }

    pub(super) fn native_flyouts(&self) -> bool {
        self.supervisor
            .as_ref()
            .is_some_and(Supervisor::has_native_flyouts)
    }

    pub(super) fn restart(&self) -> Result<(), RestartError> {
        if let Some(parent) = &self.supervisor {
            // The parent closes this dock only after it has accepted the restart.
            parent.request_restart()?;
            return Ok(());
        }
        let executable = std::env::current_exe()?;
        // Start the known executable directly: a shell extension must not delay the
        // handoff, and the current process exits only after creation succeeds.
        let mut command = std::process::Command::new(executable);
        command.args([
            "--restart-after",
            &std::process::id().to_string(),
            "--open-settings",
            self.mode().restart_argument(),
        ]);
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        request_exit(0);
        Ok(())
    }
}
