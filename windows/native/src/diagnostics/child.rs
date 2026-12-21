//! The parent retains the process handle even when a child bypasses all hooks.
//! Keep a small, directly readable timeline separate from noisy application logs.
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::time::Instant;

use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::System::Threading::GetProcessTimes;

#[cfg(target_arch = "x86_64")]
mod stacks;

#[derive(Clone, Copy, Debug)]
pub enum Role {
    Supervisor,
    Dock,
    DesktopView,
    DesktopOnly,
}

#[derive(Clone, Copy, Debug)]
pub enum Stage {
    Capture,
    Supervised,
    Starting,
    Running,
    Recovery,
    Replacing,
    Replaced,
    Stopping,
    Timeout,
}

#[derive(Clone)]
pub struct Report {
    role: Role,
    version: String,
    pid: u32,
    started: Instant,
}

impl Report {
    pub fn spawn(command: Command, role: Role, stage: Stage) -> io::Result<(Child, Self)> {
        let mut report = Self {
            role,
            version: payload_version(Path::new(command.get_program())).to_owned(),
            pid: 0,
            started: Instant::now(),
        };
        #[cfg(target_arch = "x86_64")]
        let result = stacks::spawn(command, &report, stage);
        #[cfg(not(target_arch = "x86_64"))]
        let result = {
            let mut command = command;
            command.spawn()
        };
        let child = result.inspect_err(|error| {
            let code = error.raw_os_error().unwrap_or_default();
            report.event(stage, &format!("SpawnFailed win32={code}"));
        })?;
        report.pid = child.id();
        report.event(stage, "Started");
        Ok((child, report))
    }

    pub fn ready(&self, stage: Stage, thread: u32) {
        if thread == 0 {
            self.event(stage, "Ready");
        } else {
            self.event(stage, &format!("Ready desktop_tid={thread}"));
        }
    }

    pub fn timeout(&self, stage: Stage, missed_probes: u8) {
        self.event(stage, &format!("Timeout missed_probes={missed_probes}"));
    }

    pub(crate) fn desktop_lost(&self) {
        self.event(Stage::Recovery, "RecoveryUnavailable");
    }

    pub fn dock_failure(&self, consecutive: u8, retry: bool) {
        let action = if retry {
            "Retry"
        } else {
            "RetriesExhausted"
        };
        self.event(
            Stage::Recovery,
            &format!("{action} consecutive={consecutive}"),
        );
    }

    pub fn exit(
        &self,
        child: &Child,
        status: ExitStatus,
        stage: Stage,
        context: &'static str,
    ) {
        let code = status.code().unwrap_or_default().cast_unsigned();
        let timing = process_times(child).unwrap_or_default();
        let reported = self.event(stage, &format!("Exit code=0x{code:08X}{timing}"));
        // Preserve the numeric support export and a fallback if the timeline failed.
        super::record_exit_state(
            context,
            &self.version,
            status,
            self.started.elapsed(),
            reported,
        );
    }

    fn event(&self, stage: Stage, detail: &str) -> bool {
        let line = format!(
            "{} observer={} observer_pid={} role={:?} version={} pid={} stage={stage:?} elapsed_ms={} event={detail}\n",
            super::local_timestamp(),
            env!("CARGO_PKG_VERSION"),
            std::process::id(),
            self.role,
            self.version,
            self.pid,
            self.started.elapsed().as_millis(),
        );
        append(&line).is_ok()
    }
}

fn payload_version(payload: &Path) -> &str {
    let directory = payload.parent();
    if directory.and_then(Path::parent).and_then(Path::file_name)
        != Some(std::ffi::OsStr::new("releases"))
    {
        return env!("CARGO_PKG_VERSION");
    }
    directory
        .and_then(Path::file_name)
        .and_then(std::ffi::OsStr::to_str)
        .filter(|s| s.len() <= 96 && semver::Version::parse(s).is_ok())
        .unwrap_or("unknown")
}

// Use the retained handle, never reopen a potentially reused PID. Unlike elapsed
// time these figures exclude any delay waiting for the next supervisor tick.
fn process_times(child: &Child) -> Option<String> {
    let mut times = [FILETIME::default(); 4];
    let [start, end, kernel, user] = &mut times;
    // SAFETY: Child owns the handle for the call and all outputs are distinct.
    unsafe { GetProcessTimes(HANDLE(child.as_raw_handle()), start, end, kernel, user) }
        .ok()?;
    let ticks =
        |t: &FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    let lifetime = ticks(end).checked_sub(ticks(start))? / 10_000;
    let cpu = ticks(kernel).saturating_add(ticks(user)) / 10_000;
    Some(format!(" lifetime_ms={lifetime} cpu_ms={cpu}"))
}

fn directory() -> io::Result<std::path::PathBuf> {
    let root = std::env::var_os("LOCALAPPDATA")
        .filter(|root| !root.is_empty())
        .ok_or(io::ErrorKind::NotFound)?;
    Ok(Path::new(&root).join("Lotus").join("crashes"))
}

fn append(line: &str) -> io::Result<()> {
    const LIMIT: u64 = 64 * 1024;
    let directory = directory()?;
    fs::create_dir_all(&directory)?;
    let path = directory.join("timeline.txt");
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    if file.metadata()?.len().saturating_add(line.len() as u64) > LIMIT {
        drop(file);
        fs::rename(&path, directory.join("timeline.previous.txt"))?;
        file = OpenOptions::new().create(true).append(true).open(path)?;
    }
    file.write_all(line.as_bytes())
}
