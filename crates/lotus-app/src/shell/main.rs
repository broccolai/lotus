//! Independent, opt-in sign-in launcher. No installer or policy writes.
#![windows_subsystem = "windows"]

mod supervisor;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;
use std::{fs, io};

use lotus_windows::desktop::{host, shell_present};
use lotus_windows::diagnostics::record_message;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            record_message("shell.launch", &error.to_string());
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let executable = std::env::current_exe()?;
    let mut args = std::env::args_os().skip(1);
    let argument = args.next();
    if args.next().is_some() {
        return Err("Expected a single shell command".into());
    }
    let rehearsal = match argument.as_deref().and_then(std::ffi::OsStr::to_str) {
        Some("--desktop-menu") => return host::show_desktop_menu(),
        Some("--rehearse") => true,
        Some("--recover") if host::selected_by_policy(&executable) && !host::running() => {
            return return_to_windows();
        }
        Some("--return") => return Ok(host::request_return()?),
        Some("--cancel") => return cancel(),
        Some("--arm-once") => return arm(&executable),
        None if argument.is_none() && host::selected_by_policy(&executable) => false,
        _ => return Err("No matching per-user custom shell policy".into()),
    };
    if host::running() || host::ending_session() || (rehearsal && shell_present()) {
        return Err("An existing desktop was left untouched".into());
    }
    if !rehearsal && shell_present() {
        // A competing shell won startup. Do not carry the trial into another logon.
        let _ = cancel();
        return return_to_windows();
    }
    if !rehearsal && !consume_trial(&executable) {
        return return_to_windows();
    }
    let result = supervisor::run(&executable.with_file_name("lotus.exe"), rehearsal);
    if !rehearsal
        && !host::ending_session()
        && !matches!(result, Ok(supervisor::End::SignOut))
    {
        return_to_windows()?;
    }
    result.map(|_| ())
}

fn trial_path() -> Result<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").ok_or("Missing local app data")?;
    Ok(PathBuf::from(local).join(r"Lotus\standalone-lab\next-sign-in"))
}

fn arm(executable: &Path) -> Result<()> {
    if !host::selected_by_policy(executable) || !host::can_arm_trial() {
        return Err("Select this launcher by policy and arm from Explorer or a running Lotus sign-in session".into());
    }
    for file in ["lotus.exe", "lotus-settings.exe"] {
        if !executable.with_file_name(file).is_file() {
            return Err(format!("Missing {file}").into());
        }
    }
    let path = trial_path()?;
    fs::create_dir_all(path.parent().ok_or("Missing trial directory")?)?;
    fs::write(
        path,
        executable.to_str().ok_or("Unsupported launcher path")?,
    )?;
    Ok(())
}

fn cancel() -> Result<()> {
    match fs::remove_file(trial_path()?) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn consume_trial(executable: &Path) -> bool {
    let Ok(path) = trial_path() else {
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

fn return_to_windows() -> Result<()> {
    if host::ending_session() || host::desktop_present() {
        return Ok(());
    }
    let windows = host::windows_directory()?;
    // A tray can appear before Explorer finishes creating its desktop.
    // Give it time without launching a competing copy.
    if shell_present() || Command::new(windows.join("explorer.exe")).spawn().is_ok() {
        for _ in 0..40 {
            if host::desktop_present() || host::ending_session() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    if !host::ending_session() && !host::desktop_present() {
        Command::new(windows.join(r"System32\Taskmgr.exe")).spawn()?;
        return Err("Explorer did not report a desktop. Opened Task Manager.".into());
    }
    Ok(())
}
