#![forbid(unsafe_code)]
#![windows_subsystem = "windows"]

#[cfg(not(target_os = "windows"))]
compile_error!("Lotus is a native Windows application.");

mod applications;
mod desktop;
mod error;
mod features;
mod input;
mod lifecycle;
mod message_loop;
mod presentation;
mod session;
mod settings;
mod startup;

use std::process::ExitCode;
use std::rc::Rc;

use applications::ApplicationServices;
use features::context_menu::ContextMenuRuntime;
use features::media::MediaRuntime;
use features::search::LauncherRuntime;
use features::status::StatusRuntime;
use features::switcher::SwitcherRuntime;
use lotus_core::settings::DockSettings;
use lotus_windows::desktop::host;
use lotus_windows::diagnostics;
use lotus_windows::diagnostics::responsiveness::METRICS;
use lotus_windows::system::dialog::show_unowned_error;
use presentation::monitors::MonitorDocks;
use session::Session;
use settings::SettingsRuntime;
use settings::persistence::SettingsPersistence;

struct ShellRuntime {
    persistence: SettingsPersistence,
    session: Session,
    applied: Rc<DockSettings>,
    lifecycle: lifecycle::ModuleLifecycle,
    desktop: desktop::DesktopServices,
    applications: ApplicationServices,
    launcher: LauncherRuntime,
    settings: SettingsRuntime,
    context_menu: ContextMenuRuntime,
    media: MediaRuntime,
    status: StatusRuntime,
    monitors: MonitorDocks,
    switcher: SwitcherRuntime,
}

fn main() -> ExitCode {
    if let Err(error) = lotus_windows::update::reject_automatic_update() {
        show_unowned_error("Lotus Update", &error.to_string());
        return ExitCode::FAILURE;
    }
    diagnostics::install_panic_hook();
    diagnostics::record_diagnostic(
        "process.started",
        &format!(
            "executable={:?} debug_build={}",
            std::env::current_exe(),
            cfg!(debug_assertions)
        ),
    );
    let result = startup::run();
    // The tray receiver must have been dropped before Explorer is allowed to start.
    if std::env::args_os().any(|arg| arg == "--standalone-shell")
        && let Some(parent) = host::Supervisor::inherited()
        && parent.needs_recovery()
        && let Ok(path) = std::env::current_exe()
    {
        let launcher = path.with_file_name("lotus-shell.exe");
        if let Err(error) = std::process::Command::new(launcher)
            .arg("--recover")
            .spawn()
        {
            diagnostics::record_error("standalone.recovery", &error);
        }
    }
    diagnostics::record_state(
        "process.app_returned",
        &[("success", u64::from(result.is_ok()))],
    );
    diagnostics::record_diagnostic("responsiveness", &METRICS.snapshot().to_text());
    if let Err(error) = result {
        if std::env::args_os().any(|argument| argument == "--standalone-shell")
            && host::running()
        {
            diagnostics::record_error("standalone.failed", &error);
            return ExitCode::FAILURE;
        }
        show_unowned_error("Lotus", &format!("Lotus could not continue.\n\n{error}"));
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
