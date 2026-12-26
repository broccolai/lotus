//! Independent, opt-in sign-in launcher. Setup is an explicit interactive command.
#![forbid(unsafe_code)]
#![windows_subsystem = "windows"]

mod dock;
mod event_loop;
mod material;
mod permission;
mod session;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use lotus_windows::desktop::{host, shell_present};
use lotus_windows::diagnostics::child::{Report, Role, Stage};
use lotus_windows::diagnostics::record_message;
use lotus_windows::system::dialog::show_unowned_error;
use lotus_windows::system::single_instance::SingleInstance;
use permission::{Mode, arm, cancel};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

// Propagate this outcome through chained rollback supervisors. A crash or
// spawn failure still requires the waiting launcher to take responsibility.
const RECOVERY_ATTEMPTED: u8 = 72;

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct RecoveryAttempted(Box<dyn Error>);

fn return_to_windows() -> Result<()> {
    let result = lotus_windows::desktop::return_to_windows();
    host::finish_recovery();
    result.map_err(|error| RecoveryAttempted(error).into())
}

fn main() -> ExitCode {
    lotus_windows::diagnostics::install_panic_hook();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            record_message("shell.launch", &error.to_string());
            if error.is::<RecoveryAttempted>() {
                ExitCode::from(RECOVERY_ATTEMPTED)
            } else {
                ExitCode::FAILURE
            }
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
        Some("--remove-update-files") => {
            let _profile = permission::claim_profile()?;
            return Ok(lotus_windows::update::uninstall_releases()?);
        }
        Some("--check-installed-update") => {
            return Ok(lotus_windows::update::check_installed_update()?);
        }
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
        Some("--recover") if !host::running() && recovery_selected(&executable) => {
            // A failed first frame has already consumed permission. After a
            // healthy first frame ordinary daily permission survives recovery.
            return recover_supervisor_exit();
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
        None if argument.is_none() => return boot(&executable),
        _ => return Err("No matching per-user custom shell policy".into()),
    };
    start(&executable, rehearsal)
}

// The active dock can predate the next sign-in receipt. Only its inherited
// sign-in recovery path may use the fixed launcher's policy in that case.
fn recovery_selected(executable: &Path) -> bool {
    if host::Supervisor::inherited().is_some_and(|parent| parent.needs_recovery()) {
        return host::selected_by_policy(&launcher_path(executable));
    }
    host::selected_by_policy(executable)
}

fn launcher_path(executable: &Path) -> PathBuf {
    lotus_windows::update::installed_root(executable)
        .map_or_else(|| executable.to_owned(), |dir| dir.join("lotus-shell.exe"))
}

fn boot(executable: &Path) -> Result<()> {
    use lotus_windows::update::{boot_payload, failed_startup};

    let launcher = launcher_path(executable);
    if !host::selected_by_policy(&launcher) {
        return Err("No matching desktop choice".into());
    }
    let fixed = executable == launcher;
    let Ok(selected) = boot_payload(&launcher) else {
        return return_to_windows();
    };
    if !fixed && selected.as_deref() != Some(executable) {
        return Err("This supervisor is no longer selected".into());
    }
    if failed_startup(&launcher)? {
        let target = match recover_update(&launcher) {
            Ok(Some(target)) => target,
            Ok(None) => return recover_desktop(),
            Err(error) => {
                record_message("update.rollback", &error.to_string());
                return recover_desktop();
            }
        };
        record_message("update.rollback", "Selected the last healthy release");
        // A legacy root is already waiting on us. Forward once to the exact
        // confirmed predecessor, which rechecks selection before claiming.
        if !host::selected_by_policy(&launcher)
            || !boot_payload(&launcher)
                .is_ok_and(|s| s.as_deref().unwrap_or(&launcher) == target)
        {
            return recover_desktop();
        }
        if target == executable {
            return start(executable, false);
        }
        return supervise(&target);
    }
    if fixed && let Some(payload) = selected {
        return supervise(&payload);
    }
    start(executable, false)
}

fn recover_desktop() -> Result<()> {
    if host::running() {
        return Ok(());
    }
    return_to_windows()
}

// Never hold these across child dispatch. The child acquires its own leases
// and independently verifies the receipt, policy and sign-in permission.
fn recover_update(launcher: &Path) -> Result<Option<PathBuf>> {
    let Some(_supervisor) = SingleInstance::acquire_supervisor()? else {
        return Ok(None);
    };
    let Some(_maintenance) = SingleInstance::acquire_shell_lease()? else {
        return Ok(None);
    };
    let Some(_dock) = SingleInstance::acquire(
        lotus_windows::system::startup::StartupMode::StandaloneShell,
    )?
    else {
        return Ok(None);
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
        let identity = launcher_path(executable);
        let claim = permission::claim_profile().and_then(|lease| {
            let launcher = identity.as_path();
            // Another session may have promoted a release between dispatch
            // and acquiring the cross-session profile lease.
            let selected = lotus_windows::update::boot_payload(launcher)?;
            if selected.as_deref().unwrap_or(launcher) != executable
                || !host::selected_by_policy(launcher)
                || lotus_windows::update::failed_startup(launcher)?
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
        return result
            .map(|_| ())
            .map_err(|error| RecoveryAttempted(error).into());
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
        Ok(status) if status.code() == Some(i32::from(RECOVERY_ATTEMPTED)) => Err(
            RecoveryAttempted("Payload already attempted desktop recovery".into()).into(),
        ),
        Ok(_) => recover_supervisor_exit(),
        Err(error) => {
            lotus_windows::diagnostics::record_error("shell.supervisor_start", &error);
            recover_supervisor_exit()
        }
    }
}

// The fixed launcher and the orphaned dock can both observe the same loss.
// Serialize recovery with a new supervisor without consulting a newer receipt.
fn recover_supervisor_exit() -> Result<()> {
    let Some(_owner) = SingleInstance::acquire_supervisor()? else {
        return Ok(());
    };
    recover_desktop()
}
