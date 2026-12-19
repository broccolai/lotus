//! Independent, opt-in sign-in launcher. Setup is an explicit interactive command.
#![windows_subsystem = "windows"]

mod dock;
mod material;
mod permission;
mod session;
mod supervisor;

use std::error::Error;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Duration;

use lotus_windows::desktop::{host, shell_present};
use lotus_windows::diagnostics::record_message;
use lotus_windows::single_instance::SingleInstance;
use permission::{Mode, arm, cancel};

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
        Some("--choose-desktop") => {
            return host::setup::choose(&executable, permission::arm_full, cancel);
        }
        Some("--select-lotus") => return host::setup::apply(&executable, true),
        Some("--restore-windows") => return host::setup::apply(&executable, false),
        Some("--stage-installed-update") => {
            host::setup::verify_desktop()?;
            return Ok(lotus_windows::update::stage_installed_update()?);
        }
        Some("--upgrade-sign-in") => return permission::upgrade_sign_in(&executable),
        Some("--verify-desktop") => return host::setup::verify_desktop(),
        Some("--material-helper") => return host::run_material_helper(),
        Some("--try-acrylic" | "--stop-acrylic")
            if host::selected_by_policy(&executable) =>
        {
            return Ok(host::request_material(
                argument.as_deref() == Some(std::ffi::OsStr::new("--try-acrylic")),
            )?);
        }
        Some("--desktop-view") => return host::run_desktop_view(true),
        Some("--desktop-only") => return host::run_desktop_view(false),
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
        None if argument.is_none() => {
            let root = lotus_windows::update::installed_root(&executable);
            let launcher =
                root.map_or_else(|| executable.clone(), |dir| dir.join("lotus-shell.exe"));
            if !host::selected_by_policy(&launcher) {
                return Err("No matching desktop choice".into());
            }
            match lotus_windows::update::boot_payload(&launcher) {
                Ok(Some(payload)) if executable == launcher => {
                    return match Command::new(payload).status() {
                        Ok(status) if status.success() => Ok(()),
                        _ => return_to_windows(),
                    };
                }
                Ok(Some(payload)) if payload == executable => (),
                Ok(None) if launcher == executable => (),
                _ => return return_to_windows(),
            }
            return start(&executable, false);
        }
        _ => return Err("No matching per-user custom shell policy".into()),
    };
    start(&executable, rehearsal)
}

fn start(executable: &Path, rehearsal: bool) -> Result<()> {
    if host::running() || host::ending_session() || (rehearsal && shell_present()) {
        return Err("An existing desktop was left untouched".into());
    }
    if !rehearsal && shell_present() {
        // Winlogon can relaunch us after Explorer has already recovered.
        if let Err(error) = permission::discard_one_use() {
            record_message("shell.permission", &error.to_string());
        }
        return return_to_windows();
    }

    // Serialize supervisors before deciding whether contention needs Explorer recovery.
    let _supervisor = match SingleInstance::acquire_supervisor() {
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
    let _lease = match SingleInstance::acquire_shell_lease() {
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
    // The profile lease spans every pending grant, including error cleanup.
    let (mode, _profile) = if rehearsal {
        (Mode::Rehearsal, None)
    } else {
        let identity = lotus_windows::update::installed_root(executable)
            .map(|root| root.join("lotus-shell.exe"));
        let claim = permission::claim_profile().and_then(|lease| {
            Ok((
                permission::begin(identity.as_deref().unwrap_or(executable))?,
                Some(lease),
            ))
        });
        match claim {
            Ok((Some(mode), lease)) => (mode, lease),
            Ok((None, _)) => return return_to_windows(),
            Err(error) => {
                record_message("shell.permission", &error.to_string());
                return_to_windows()?;
                lotus_windows::dialog::show_unowned_error(
                    "Lotus sign-in",
                    &error.to_string(),
                );
                return Ok(());
            }
        }
    };
    let result = supervisor::run(&executable.with_file_name("lotus.exe"), mode);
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
