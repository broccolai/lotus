//! Independent, opt-in sign-in launcher. No installer or policy writes.
#![windows_subsystem = "windows"]

mod material;
mod permission;
mod supervisor;
use std::error::Error;
use std::process::{Command, ExitCode};
use std::time::Duration;

use lotus_windows::desktop::{host, shell_present};
use lotus_windows::diagnostics::record_message;
use permission::{arm, begin_daily, cancel, consume_trial};
use supervisor::Mode;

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
        Some("--material-helper") => return host::run_material_helper(),
        Some("--try-acrylic" | "--stop-acrylic")
            if host::selected_by_policy(&executable) =>
        {
            return Ok(host::request_material(
                argument.as_deref() == Some(std::ffi::OsStr::new("--try-acrylic")),
            )?);
        }
        Some("--desktop-menu") => return host::show_desktop_menu(),
        Some("--rehearse") => true,
        Some("--recover") if host::selected_by_policy(&executable) && !host::running() => {
            // A failed first frame has already consumed permission. After a
            // healthy first frame ordinary daily permission survives recovery.
            return return_to_windows();
        }
        Some("--return") => return Ok(host::request_return()?),
        Some("--cancel") => return cancel(),
        Some("--check-native-services") => return host::check_native_services(),
        #[cfg(debug_assertions)]
        Some("--check-native-snap") => return host::check_native_snap(),
        Some("--try-native-once") => return permission::arm_native(&executable, false),
        Some("--enable-native-sign-in") => {
            return permission::arm_native(&executable, true);
        }
        Some("--cancel-native") => return permission::cancel_native(),
        Some("--arm-once") => return arm(&executable, false),
        Some("--enable-sign-in") => return arm(&executable, true),
        None if argument.is_none() && host::selected_by_policy(&executable) => false,
        _ => return Err("No matching per-user custom shell policy".into()),
    };
    if host::running() || host::ending_session() || (rehearsal && shell_present()) {
        return Err("An existing desktop was left untouched".into());
    }
    if !rehearsal && shell_present() {
        // A competing shell won startup. Do not carry the trial into another logon.
        // Winlogon can relaunch us after Explorer has already recovered.
        // Discard one-use requests without wiping a confirmed daily setup.
        permission::cancel_native_once()?;
        let _ = consume_trial(&executable);
        return return_to_windows();
    }
    // Serialize supervisors before deciding whether contention needs Explorer recovery.
    let _supervisor =
        match lotus_windows::single_instance::SingleInstance::acquire_supervisor() {
            Ok(Some(instance)) => instance,
            Ok(None) => {
                return Err("Lotus supervisor is already running".into());
            }
            Err(error) if rehearsal => return Err(error.into()),
            Err(error) => {
                record_message("shell.maintenance", &error.to_string());
                return return_to_windows();
            }
        };
    let _lease = match lotus_windows::single_instance::SingleInstance::acquire_shell_lease()
    {
        Ok(Some(lease)) => lease,
        result => {
            record_message(
                "shell.maintenance",
                &format!("Desktop lease unavailable: {:?}", result.err()),
            );
            if !rehearsal && !host::running() {
                return return_to_windows();
            }
            return Err("Lotus is already running or undergoing maintenance".into());
        }
    };
    let mode = if rehearsal {
        Mode::Rehearsal
    } else if begin_daily(&executable) {
        if permission::consume_native(&executable) {
            Mode::NativeTrial
        } else if permission::begin_native_daily(&executable) {
            Mode::NativeDaily
        } else {
            Mode::Daily
        }
    } else if consume_trial(&executable) {
        Mode::Once
    } else {
        return return_to_windows();
    };
    let result = supervisor::run(&executable.with_file_name("lotus.exe"), mode);
    // A native controller failure must not disable a healthy daily setup.
    // Before the first responsive frame the daily marker is already disarmed.
    if mode == Mode::Daily && result.is_err() {
        let _ = cancel();
    }
    if !rehearsal
        && !host::ending_session()
        && !matches!(result, Ok(supervisor::End::SignOut))
    {
        return_to_windows()?;
    }
    result.map(|_| ())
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
