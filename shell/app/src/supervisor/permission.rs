//! Only the supervisor moves armed markers into pending ones. Commands can revoke
//! pending permission, but cannot create it. Restoration never writes a new grant.
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use lotus_windows::desktop::host;
use lotus_windows::diagnostics::{record_diagnostic, record_message};

use super::Result;

const ONCE: &str = "next-sign-in";
const DAILY: &str = "daily-sign-in";
const STARTING: &str = "starting";
const TRIAL: &str = "native-once";
const NATIVE: &str = "native-daily";
const RUNNING: &str = "native-running";
// A constraint, never a grant. It survives failed and interrupted attempts so
// the ordinary first-frame renewal cannot silently select a reduced desktop.
const FULL: &str = "full-required";
const NATIVE_MARKERS: &[&str] = &[RUNNING, NATIVE, TRIAL];
const ALL: &[&str] = &[STARTING, DAILY, ONCE, RUNNING, NATIVE, TRIAL];

pub(super) enum Mode {
    Rehearsal,
    Once,
    Daily(Pending, Native),
    Full(Pending, Pending),
}

pub(super) enum Native {
    Off,
    DesktopOnly,
    Trial,
    Recurring(Pending),
}

// Local Windows mutexes are per logon session. A second session sharing
// this profile must not consume or retire the first session's pending files.
// A separate short lock below keeps cancellation available during sign-in.
pub(super) fn claim_profile() -> Result<File> {
    let root = host::profile_directory().ok_or("Missing local app data")?;
    fs::create_dir_all(&root)?;
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("session.lock"))?;
    file.try_lock()?;
    Ok(file)
}

// The supervisor mutex excludes other supervisors, but not --cancel or a fresh
// --enable-* command. Serialize only marker transactions, never COM or dock work.
struct Markers {
    root: PathBuf,
    _lock: File,
}

impl Markers {
    fn open() -> Result<Self> {
        let root = host::profile_directory().ok_or("Missing local app data")?;
        fs::create_dir_all(&root)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("permission.lock"))?;
        for _ in 0..100 {
            match lock.try_lock() {
                Ok(()) => return Ok(Self { root, _lock: lock }),
                Err(fs::TryLockError::WouldBlock) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(fs::TryLockError::Error(error)) => return Err(error.into()),
            }
        }
        Err("Timed out waiting for sign-in permission".into())
    }

    fn matches(&self, name: &str, executable: &Path) -> bool {
        fs::read_to_string(self.root.join(name))
            .is_ok_and(|value| Path::new(&value) == executable)
    }

    fn fresh_once(&self, executable: &Path) -> bool {
        self.matches(ONCE, executable)
            && fs::metadata(self.root.join(ONCE))
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|time| time.elapsed().ok())
                .is_some_and(|age| age < Duration::from_secs(3600))
    }

    fn remove(&self, names: &[&str]) -> io::Result<()> {
        // A damaged marker must not prevent cancellation of the others.
        let mut result = Ok(());
        for name in names {
            if let Err(error) = remove(&self.root.join(name)) {
                result = Err(error);
            }
        }
        result
    }

    fn publish(&self, executable: &Path, name: &str) -> Result<()> {
        let contents = executable.to_str().ok_or("Unsupported launcher path")?;
        self.write_record(name, contents, true)
    }

    fn write_record(&self, name: &str, contents: &str, durable: bool) -> Result<()> {
        let pending = self.root.join(format!("{name}-{}.tmp", std::process::id()));
        let mut file = File::create_new(&pending)?;
        let written = file.write_all(contents.as_bytes()).and_then(|()| {
            if durable {
                file.sync_all()
            } else {
                Ok(())
            }
        });
        drop(file);
        if let Err(error) =
            written.and_then(|()| fs::rename(&pending, self.root.join(name)))
        {
            let _ = remove(&pending);
            return Err(error.into());
        }
        Ok(())
    }

    fn claim(
        &self,
        executable: &Path,
        armed: &'static str,
        pending: &str,
    ) -> io::Result<Pending> {
        let path = self.root.join(pending);
        fs::rename(self.root.join(armed), &path)?;
        Ok(Pending {
            path,
            armed,
            executable: executable.to_owned(),
        })
    }

    // Display-only, never a grant. Publish a complete file under the marker lock
    // so a diagnostic failure cannot change the permission transaction.
    fn outcome(&self, reason: &str) {
        if let Err(error) = self.write_record("native-outcome", reason, false) {
            record_message("shell.outcome", &error.to_string());
        }
    }

    fn require_full(&self, executable: &Path) -> Result<()> {
        if ![FULL, DAILY, NATIVE]
            .iter()
            .all(|name| self.matches(name, executable))
            || self.root.join(STARTING).try_exists()?
            || self.root.join(RUNNING).try_exists()?
            || self.root.join(TRIAL).try_exists()?
            || self.root.join(ONCE).try_exists()?
        {
            return Err("Full Lotus sign-in is incomplete or was interrupted. Restore Windows in Lotus desktop choice, then open Setup again.".into());
        }
        Ok(())
    }

    fn begin_full(self, executable: &Path) -> Result<Mode> {
        self.require_full(executable)?;
        // Verification may read the symbol cache. Leave cancellation available
        // and keep both grants armed on a compatibility refusal.
        drop(self);
        let compatible = verify_daily(executable);
        let markers = Self::open()?;
        markers.require_full(executable)?;
        if let Err(error) = compatible {
            markers.outcome("deferred");
            return Err(
                format!("Full Lotus services could not be verified: {error}").into(),
            );
        }
        let daily = markers.claim(executable, DAILY, STARTING)?;
        let native = markers.claim(executable, NATIVE, RUNNING)?;
        markers.outcome("pending");
        Ok(Mode::Full(daily, native))
    }

    fn native(self, executable: &Path) -> Result<Native> {
        let trial = self.matches(TRIAL, executable);
        let interrupted = self.matches(RUNNING, executable);
        if interrupted {
            self.outcome("interrupted");
            record_diagnostic(
                "shell.native_daily",
                "Previous sign-in ended before confirmation",
            );
        }
        self.remove(&[TRIAL, RUNNING])?;
        if trial {
            // Even an interrupted or inconsistent choice cannot grant both.
            if self.matches(NATIVE, executable) {
                self.remove(&[NATIVE])?;
            }
            return Ok(Native::Trial);
        }
        if !self.matches(NATIVE, executable) {
            // Regular sign-in can use Shell32 independently of the immersive services.
            // After an interrupted startup keep the minimal recovery desktop.
            return Ok(if interrupted {
                Native::Off
            } else {
                Native::DesktopOnly
            });
        }
        // A compatibility refusal happens before any service starts. Keep the
        // user's choice intact, but recheck cancellation after the disk reads.
        drop(self);
        let compatible = verify_daily(executable);
        let markers = Self::open()?;
        if !markers.matches(STARTING, executable) || !markers.matches(NATIVE, executable) {
            return Ok(Native::Off);
        }
        if let Err(error) = compatible {
            markers.outcome("deferred");
            record_message("shell.native_daily", &format!("Services deferred: {error}"));
            return Ok(Native::DesktopOnly);
        }
        let pending = markers.claim(executable, NATIVE, RUNNING)?;
        markers.outcome("pending");
        Ok(Native::Recurring(pending))
    }
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

// Dropping an unconfirmed attempt consumes it, including on early errors.
// Only the original pending file can restore consent.
pub(super) struct Pending {
    path: PathBuf,
    armed: &'static str,
    executable: PathBuf,
}

impl Pending {
    // A cancellation or replacement during the retry budget invalidates
    // the attempt. Serialize this decision with --cancel and fresh grants.
    pub(super) fn failed_startup(
        &self,
        attempt: lotus_windows::update::StartupAttempt,
    ) -> Result<()> {
        let markers = Markers::open()?;
        if markers.matches(STARTING, &self.executable)
            && host::selected_by_policy(&self.executable)
        {
            attempt.exhausted()?;
        }
        Ok(())
    }

    pub(super) fn decline(self, reason: &'static str) {
        if self.armed == NATIVE
            && let Ok(markers) = Markers::open()
            && markers.matches(RUNNING, &self.executable)
        {
            markers.outcome(reason);
        }
    }

    pub(super) fn restore(self) -> Result<()> {
        let markers = Markers::open()?;
        if !self.path.try_exists()? {
            record_diagnostic("shell.permission", "Pending choice cancelled or superseded");
            return Ok(());
        }
        let target = markers.root.join(self.armed);
        if target.try_exists()?
            || Path::new(&fs::read_to_string(&self.path)?) != self.executable
            || (self.armed == NATIVE && !markers.matches(DAILY, &self.executable))
        {
            return Err("Sign-in permission changed during startup".into());
        }
        fs::rename(&self.path, target)?;
        if self.armed == NATIVE {
            markers.outcome("confirmed");
            drop(markers);
            record_diagnostic("shell.native_daily", "Recurring native sign-in confirmed");
        }
        Ok(())
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Err(error) = remove(&self.path) {
            record_message("shell.permission", &error.to_string());
        }
    }
}

fn check_launcher(executable: &Path) -> Result<()> {
    if !host::selected_by_policy(executable) || !host::can_arm_trial() {
        return Err("Select this launcher by policy and arm from Explorer or a running Lotus sign-in session".into());
    }
    for file in ["lotus.exe", "lotus-settings.exe"] {
        if !executable.with_file_name(file).is_file() {
            return Err(format!("Missing {file}").into());
        }
    }
    Ok(())
}

pub(super) fn arm_full(executable: &Path, daily: bool) -> Result<()> {
    if !daily {
        return Err("Full Lotus services require recurring sign-in".into());
    }
    check_launcher(executable)?;
    verify_daily(executable)?;
    check_launcher(executable)?;
    let markers = Markers::open()?;
    publish_full(&markers, executable)
}

pub(super) fn upgrade_sign_in(executable: &Path) -> Result<()> {
    check_launcher(executable)?;
    verify_daily(executable)?;
    let markers = Markers::open()?;
    if !markers.matches(DAILY, executable)
        || [STARTING, ONCE, RUNNING, TRIAL]
            .iter()
            .any(|name| markers.root.join(name).exists())
        || !host::selected_by_policy(executable)
    {
        return Err("Recurring desktop selection changed during setup".into());
    }
    publish_full(&markers, executable)
}

fn publish_full(markers: &Markers, executable: &Path) -> Result<()> {
    // Publish the constraint first. An interrupted upgrade must never leave a
    // newly usable ordinary grant. Publish daily last on a fresh installation.
    markers.publish(executable, FULL)?;
    markers.remove(&[STARTING, ONCE, RUNNING, TRIAL])?;
    markers.publish(executable, NATIVE)?;
    markers.publish(executable, DAILY)?;
    markers.outcome("full-requested");
    Ok(())
}

pub(super) fn arm(executable: &Path, daily: bool) -> Result<()> {
    check_launcher(executable)?;
    let markers = Markers::open()?;
    if markers.matches(NATIVE, executable) || markers.matches(RUNNING, executable) {
        markers.outcome("ordinary-requested");
    }
    markers.remove(ALL)?;
    markers.remove(&[FULL])?;
    let name = if daily {
        DAILY
    } else {
        ONCE
    };
    markers.publish(executable, name)
}

pub(super) fn arm_native(executable: &Path, daily: bool) -> Result<()> {
    if !host::selected_by_policy(executable) || !host::can_arm_trial() {
        return Err("Native services require a healthy recurring Lotus setup".into());
    }
    if daily {
        verify_daily(executable)?;
    } else {
        host::verify_native_trial()?;
    }
    let markers = Markers::open()?;
    if !markers.matches(DAILY, executable) {
        return Err("Native services require a healthy recurring Lotus setup".into());
    }
    markers.remove(NATIVE_MARKERS)?;
    if daily {
        markers.publish(executable, NATIVE)
    } else {
        markers.publish(executable, TRIAL)?;
        markers.remove(&[FULL])?;
        Ok(())
    }
}

fn verify_daily(executable: &Path) -> Result<()> {
    // Debug lab selection may add components or omit the broker.
    if cfg!(debug_assertions) && executable == Path::new(r"C:\LotusLab\lotus-shell.exe") {
        return Err("Lab launchers support one-use diagnostics only".into());
    }
    host::verify_daily_services()
}

pub(super) fn cancel() -> Result<()> {
    let markers = Markers::open()?;
    markers.remove(ALL)?;
    markers.remove(&[FULL])?;
    markers.outcome("cancelled");
    Ok(())
}

pub(super) fn cancel_native() -> Result<()> {
    let markers = Markers::open()?;
    markers.remove(NATIVE_MARKERS)?;
    markers.remove(&[FULL])?;
    markers.outcome("cancelled");
    Ok(())
}

pub(super) fn discard_one_use() -> Result<()> {
    Ok(Markers::open()?.remove(&[ONCE, TRIAL])?)
}

// Read-only eligibility check under the same marker transaction as recovery.
// The dispatched supervisor still has to claim and verify every grant itself.
pub(super) fn recover_update(launcher: &Path) -> Result<Option<PathBuf>> {
    let markers = Markers::open()?;
    Ok(lotus_windows::update::recover_startup(launcher, || {
        if host::running()
            || host::ending_session()
            || lotus_windows::desktop::shell_present()
            || !host::selected_by_policy(launcher)
        {
            return false;
        }
        match markers.root.join(FULL).try_exists() {
            Ok(true) => markers.require_full(launcher).is_ok(),
            Ok(false) => markers.matches(DAILY, launcher) || markers.fresh_once(launcher),
            Err(_) => false,
        }
    })?)
}

pub(super) fn begin(executable: &Path) -> Result<Option<Mode>> {
    let markers = Markers::open()?;
    if markers.root.join(FULL).try_exists()? {
        return markers.begin_full(executable).map(Some);
    }
    if markers.matches(DAILY, executable) {
        markers.remove(&[ONCE])?;
        let daily = markers.claim(executable, DAILY, STARTING)?;
        let native = markers.native(executable).unwrap_or_else(|error| {
            record_message("shell.native_daily", &error.to_string());
            Native::Off
        });
        return Ok(Some(Mode::Daily(daily, native)));
    }

    // Leftovers from an interrupted attempt are never grants. Only a new
    // supervisor can retire them. A one-use launch also requires a fresh request.
    let once = markers.fresh_once(executable);
    markers.remove(&[ONCE, STARTING, TRIAL, RUNNING])?;
    Ok(once.then_some(Mode::Once))
}

#[test]
fn full_upgrade_cannot_silently_drop_native_services() -> Result<()> {
    let root = std::env::temp_dir().join(format!("lotus-full-{}", std::process::id()));
    fs::create_dir(&root)?;
    let markers = Markers {
        _lock: File::create_new(root.join("permission.lock"))?,
        root: root.clone(),
    };
    let launcher = Path::new(r"C:\Lotus\lotus-shell.exe");
    markers.publish(launcher, DAILY)?;
    publish_full(&markers, launcher)?;
    markers.require_full(launcher)?;
    markers.remove(&[NATIVE])?;
    assert!(markers.require_full(launcher).is_err());
    assert!(markers.matches(FULL, launcher));
    drop(markers);
    fs::remove_dir_all(root)?;
    Ok(())
}
