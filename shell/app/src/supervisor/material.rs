//! The policy service outlives dock restarts but cannot outlive the sign-in host.
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use lotus_windows::desktop::host::{self, SessionProbe};
use lotus_windows::diagnostics::{record_diagnostic, record_error, record_message};

const LOG: &str = "shell.components";

#[derive(Default)]
pub(super) struct Experiment(Option<Helper>);

struct Helper {
    process: Child,
    started: Instant,
    ready: bool,
    sampled: bool,
}

impl Experiment {
    pub(super) fn start(&mut self, probe: &mut SessionProbe) {
        if self.0.is_some() {
            return;
        }
        probe.sample("before-components");
        match spawn() {
            Ok(process) => {
                self.0 = Some(Helper {
                    process,
                    started: Instant::now(),
                    ready: false,
                    sampled: false,
                });
            }
            Err(error) => record_error(LOG, &error),
        }
    }

    pub(super) fn ready(&mut self, pid: u32, probe: &mut SessionProbe) {
        if let Some(helper) = &mut self.0
            && helper.process.id() == pid
            && !helper.ready
        {
            helper.ready = true;
            helper.started = Instant::now();
            probe.sample("components-ready");
        }
    }

    pub(super) fn poll(&mut self, probe: &mut SessionProbe) {
        let Some(helper) = &mut self.0 else {
            return;
        };
        match helper.process.try_wait() {
            Ok(Some(status)) => {
                record_diagnostic(LOG, &format!("helper ended {status}"));
                self.0 = None;
                probe.sample("components-exited");
            }
            Ok(None)
                if !helper.ready && helper.started.elapsed() >= Duration::from_secs(15) =>
            {
                record_message(LOG, "Startup timeout");
                self.stop(probe);
            }
            Ok(None)
                if helper.ready
                    && !helper.sampled
                    && helper.started.elapsed() >= Duration::from_secs(5) =>
            {
                probe.sample("components-settled");
                helper.sampled = true;
            }
            Ok(None) => {}
            Err(error) => {
                record_error(LOG, &error);
                self.stop(probe);
            }
        }
    }

    pub(super) fn stop(&mut self, probe: &mut SessionProbe) {
        drop(self.0.take());
        probe.sample("components-stopped");
    }
}

fn spawn() -> std::io::Result<Child> {
    let mut command = Command::new(std::env::current_exe()?);
    host::attach(&mut command, false);
    command
        .arg("--material-helper")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

impl Drop for Helper {
    fn drop(&mut self) {
        // EOF requests orderly COM shutdown. Bound the wait for this child only.
        drop(self.process.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if matches!(self.process.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if self.process.kill().is_ok() {
            let _ = self.process.wait();
            record_message(LOG, "Stopped unresponsive material helper");
        }
    }
}
