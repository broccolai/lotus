#![windows_subsystem = "windows"]

#[cfg(not(target_os = "windows"))]
compile_error!("Lotus is a native Windows application.");

use std::process::ExitCode;

mod app;

fn main() -> ExitCode {
    if let Err(error) = lotus_windows::update::reject_automatic_update() {
        lotus_windows::dialog::show_unowned_error("Lotus Update", &error.to_string());
        return ExitCode::FAILURE;
    }
    lotus_windows::diagnostics::install_panic_hook();
    lotus_windows::diagnostics::record_diagnostic(
        "process.started",
        &format!(
            "executable={:?} debug_build={}",
            std::env::current_exe(),
            cfg!(debug_assertions)
        ),
    );
    let result = app::run();
    // The tray receiver must have been dropped before Explorer is allowed to start.
    if std::env::args_os().any(|arg| arg == "--standalone-shell")
        && let Some(parent) = lotus_windows::desktop::host::Supervisor::inherited()
        && parent.needs_recovery()
        && let Ok(path) = std::env::current_exe()
    {
        let launcher = path.with_file_name("lotus-shell.exe");
        if let Err(error) = std::process::Command::new(launcher)
            .arg("--recover")
            .spawn()
        {
            lotus_windows::diagnostics::record_error("standalone.recovery", &error);
        }
    }
    lotus_windows::diagnostics::record_state(
        "process.app_returned",
        &[("success", u64::from(result.is_ok()))],
    );
    lotus_windows::diagnostics::record_diagnostic(
        "responsiveness",
        &lotus_windows::responsiveness::METRICS.snapshot().to_text(),
    );
    if let Err(error) = result {
        if std::env::args_os().any(|argument| argument == "--standalone-shell")
            && lotus_windows::desktop::host::running()
        {
            lotus_windows::diagnostics::record_error("standalone.failed", &error);
            return ExitCode::FAILURE;
        }
        lotus_windows::dialog::show_unowned_error(
            "Lotus",
            &format!("Lotus could not continue.\n\n{error}"),
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
