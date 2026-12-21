//! Independent, opt-in sign-in launcher. Setup is an explicit interactive command.
#![forbid(unsafe_code)]
#![windows_subsystem = "windows"]

mod dock;
mod event_loop;
mod material;
mod permission;
mod session;

use std::error::Error;
use std::path::Path;
use std::process::{Command, ExitCode};

use lotus_windows::desktop::{host, return_to_windows, shell_present};
use lotus_windows::diagnostics::child::{Report, Role, Stage};
use lotus_windows::diagnostics::record_message;
use lotus_windows::system::dialog::show_unowned_error;
use lotus_windows::system::single_instance::SingleInstance;
use permission::{Mode, arm, cancel};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    lotus_windows::diagnostics::install_panic_hook();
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
        Some("--restore-desktop") => {
            return host::setup::restore_desktop(&executable, cancel);
        }
        Some("--choose-desktop") => {
            return host::setup::choose(&executable, permission::arm_full, cancel);
        }
        Some("--welcome-guard") => return host::guard_desktop_switch(&executable),
        Some("--repair-welcome") => return host::setup::apply_repair(&executable),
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
            if executable == launcher && lotus_windows::update::failed_startup(&launcher) {
                match recover_update(&launcher) {
                    Ok(true) => record_message(
                        "update.rollback",
                        "Selected the last healthy release",
                    ),
                    Ok(false) => {}
                    Err(error) => record_message("update.rollback", &error.to_string()),
                }
            }
            match lotus_windows::update::boot_payload(&launcher) {
                Ok(Some(payload)) if executable == launcher => {
                    return supervise(&payload);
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

// Never hold these across child dispatch. The child acquires its own leases
// and independently verifies the receipt, policy and sign-in permission.
fn recover_update(launcher: &Path) -> Result<bool> {
    let Some(_supervisor) = SingleInstance::acquire_supervisor()? else {
        return Ok(false);
    };
    let Some(_maintenance) = SingleInstance::acquire_shell_lease()? else {
        return Ok(false);
    };
    let Some(_dock) = SingleInstance::acquire(
        lotus_windows::system::startup::StartupMode::StandaloneShell,
    )?
    else {
        return Ok(false);
    };
    let _profile = permission::claim_profile()?;
    permission::recover_update(launcher)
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
    if !rehearsal {
        host::begin_desktop_switch(executable);
    }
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
            let launcher = identity.as_deref().unwrap_or(executable);
            // Another session may have promoted a release between dispatch
            // and acquiring the cross-session profile lease.
            let selected = lotus_windows::update::boot_payload(launcher)?;
            if selected.as_deref().unwrap_or(launcher) != executable
                || !host::selected_by_policy(launcher)
            {
                return Ok((None, Some(lease)));
            }
            Ok((permission::begin(launcher)?, Some(lease)))
        });
        match claim {
            Ok((Some(mode), lease)) => (mode, lease),
            Ok((None, _)) => return return_to_windows(),
            Err(error) => {
                record_message("shell.permission", &error.to_string());
                return_to_windows()?;
                show_unowned_error("Lotus sign-in", &error.to_string());
                return Ok(());
            }
        }
    };
    let result = event_loop::run(&executable.with_file_name("lotus.exe"), mode);
    if !rehearsal
        && !host::ending_session()
        && !matches!(result, Ok(event_loop::End::SignOut))
    {
        return_to_windows()?;
    }
    result.map(|_| ())
}

fn supervise(payload: &Path) -> Result<()> {
    let result = Report::spawn(Command::new(payload), Role::Supervisor, Stage::Starting)
        .and_then(|(mut child, report)| {
            let status = child.wait()?;
            report.exit(&child, status, Stage::Supervised, "shell.exit.supervisor");
            Ok(status)
        });
    match result {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => return_to_windows(),
        Err(error) => {
            lotus_windows::diagnostics::record_error("shell.supervisor_start", &error);
            return_to_windows()
        }
    }
}
