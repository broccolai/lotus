//! Sign-in permission belongs to one exact launcher. Only the supervisor
//! can restore recurring permission after the first responsive frame.
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use lotus_windows::desktop::host;

use super::Result;

fn permission_path() -> Result<PathBuf> {
    Ok(host::profile_directory()
        .ok_or("Missing local app data")?
        .join("next-sign-in"))
}

pub(super) fn arm(executable: &Path, daily: bool) -> Result<()> {
    if !host::selected_by_policy(executable) || !host::can_arm_trial() {
        return Err("Select this launcher by policy and arm from Explorer or a running Lotus sign-in session".into());
    }
    for file in ["lotus.exe", "lotus-settings.exe"] {
        if !executable.with_file_name(file).is_file() {
            return Err(format!("Missing {file}").into());
        }
    }
    cancel()?;
    let mut path = permission_path()?;
    if daily {
        path.set_file_name("daily-sign-in");
    }
    publish(executable, &path)
}

fn publish(executable: &Path, path: &Path) -> Result<()> {
    fs::create_dir_all(path.parent().ok_or("Missing trial directory")?)?;
    let pending = path.with_file_name(format!("permission-{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&pending)?;
    let publish = (|| -> Result<()> {
        use std::io::Write;
        file.write_all(
            executable
                .to_str()
                .ok_or("Unsupported launcher path")?
                .as_bytes(),
        )?;
        file.sync_all()?;
        drop(file);
        fs::rename(&pending, path)?;
        Ok(())
    })();
    if publish.is_err() {
        let _ = fs::remove_file(pending);
    }
    publish?;
    Ok(())
}

pub(super) fn cancel() -> Result<()> {
    let path = permission_path()?;
    cancel_native()?;
    for file in [
        path.with_file_name("daily-sign-in"),
        path.with_file_name("starting"),
        path,
    ] {
        if let Err(error) = fs::remove_file(file)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error.into());
        }
    }
    Ok(())
}

// Remove recurring permission before any shell work. A crash or power loss
// before the first responsive dock leaves the next login in Explorer.
pub(super) fn begin_daily(executable: &Path) -> bool {
    let Ok(path) = permission_path() else {
        return false;
    };
    let daily = path.with_file_name("daily-sign-in");
    fs::read_to_string(&daily).is_ok_and(|value| Path::new(&value) == executable)
        && fs::rename(daily, path.with_file_name("starting")).is_ok()
}

pub(super) fn confirm_daily() -> Result<()> {
    let path = permission_path()?;
    fs::rename(
        path.with_file_name("starting"),
        path.with_file_name("daily-sign-in"),
    )?;
    Ok(())
}

pub(super) fn consume_trial(executable: &Path) -> bool {
    let Ok(path) = permission_path() else {
        return false;
    };
    let Ok(contents) = fs::read_to_string(&path) else {
        return false;
    };
    let age = fs::metadata(&path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.elapsed().ok());
    // A stale, mismatched or undeletable request must never start a trial.
    fs::remove_file(path).is_ok()
        && Path::new(&contents) == executable
        && age.is_some_and(|age| age < Duration::from_secs(3600))
}

pub(super) fn arm_native(executable: &Path, daily: bool) -> Result<()> {
    let path = permission_path()?;
    if !host::selected_by_policy(executable)
        || !host::can_arm_trial()
        || Path::new(&fs::read_to_string(path.with_file_name("daily-sign-in"))?)
            != executable
    {
        return Err("Native services require a healthy recurring Lotus setup".into());
    }
    if daily {
        verify_daily(executable)?;
    } else {
        host::verify_native_trial()?;
    }
    // A fresh choice supersedes pending requests and in-session renewal.
    cancel_native()?;
    let name = if daily {
        "native-daily"
    } else {
        "native-once"
    };
    publish(executable, &path.with_file_name(name))
}

fn verify_daily(executable: &Path) -> Result<()> {
    // Debug lab selection may add components or omit the broker. Exclude
    // its launcher even if its configuration changes during startup.
    if cfg!(debug_assertions) && executable == Path::new(r"C:\LotusLab\lotus-shell.exe") {
        return Err("Lab launchers support one-use diagnostics only".into());
    }
    host::verify_native_trial()
}

pub(super) fn begin_native_daily(executable: &Path) -> bool {
    let attempt = || -> Result<bool> {
        let path = permission_path()?;
        let daily = path.with_file_name("native-daily");
        if !daily.try_exists()? || Path::new(&fs::read_to_string(&daily)?) != executable {
            return Ok(false);
        }
        // A crash or build mismatch leaves only ordinary daily permission.
        fs::rename(daily, path.with_file_name("native-running"))?;
        verify_daily(executable)?;
        Ok(true)
    };
    attempt().unwrap_or_else(|error| {
        lotus_windows::diagnostics::record_message(
            "shell.native_daily",
            &error.to_string(),
        );
        false
    })
}

pub(super) fn renew_native_daily() -> Result<()> {
    let path = permission_path()?;
    // Cancellation removes the source, so shutdown cannot recreate consent.
    let running = path.with_file_name("native-running");
    if running.try_exists()? {
        fs::rename(running, path.with_file_name("native-daily"))?;
    }
    Ok(())
}

pub(super) fn consume_native(executable: &Path) -> bool {
    let Ok(path) = permission_path() else {
        return false;
    };
    let path = path.with_file_name("native-once");
    let Ok(content) = fs::read_to_string(&path) else {
        return false;
    };
    fs::remove_file(path).is_ok() && Path::new(&content) == executable
}

pub(super) fn cancel_native_once() -> Result<()> {
    let path = permission_path()?.with_file_name("native-once");
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

pub(super) fn cancel_native() -> Result<()> {
    let path = permission_path()?;
    for name in ["native-running", "native-daily"] {
        if let Err(error) = fs::remove_file(path.with_file_name(name))
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error.into());
        }
    }
    cancel_native_once()
}
