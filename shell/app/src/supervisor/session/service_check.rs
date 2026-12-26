//! One external check per successful Start, even across dock restarts.
use std::io;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use lotus_windows::diagnostics::record_message;

use super::{Controller, LOG};

pub(super) enum ServiceCheck {
    Waiting,
    Checking(Child, Instant),
    Passed,
    Failed,
}

impl ServiceCheck {
    pub(super) fn poll(&mut self, controller: &Controller) -> io::Result<()> {
        if matches!(self, Self::Waiting) {
            // The child publishes readiness after Start. The local STA
            // instead sends a single notification that must be consumed once.
            if let Controller::Local(local) = controller
                && !local.take_started()
            {
                return Ok(());
            }
            let child = Command::new(std::env::current_exe()?)
                .arg("--check-native-services")
                .spawn()?;
            *self = Self::Checking(child, Instant::now());
        }
        self.collect()
    }

    // Sign-out can beat the next timer. Collect once without starting a new
    // check, then release the client before the controller shuts down.
    pub(super) fn finish(mut self) -> bool {
        if let Err(error) = self.collect() {
            record_message(LOG, &error.to_string());
        }
        matches!(self, Self::Passed)
    }

    fn collect(&mut self) -> io::Result<()> {
        if let Self::Checking(child, started) = self {
            if started.elapsed() >= Duration::from_secs(30) {
                return Err(io::Error::other(format!(
                    "Native service check timed out (pid={})",
                    child.id()
                )));
            }
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    return Err(io::Error::other(format!(
                        "Native service check failed (pid={}, {status})",
                        child.id()
                    )));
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
