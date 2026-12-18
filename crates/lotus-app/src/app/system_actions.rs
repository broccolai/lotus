use lotus_windows::WindowHandle;
use lotus_windows::activation::{launch_target, request_screen_clip};
use lotus_windows::dialog::{confirm_restart, confirm_shutdown, show_error};
use lotus_windows::interaction::request_exit;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SystemAction {
    OpenFiles,
    TaskManager,
    OpenQuickSettings,
    OpenAvailableNetworks,
    OpenVolumeMixer,
    ShowDesktop,
    Snip,
    LockComputer,
    SignOut,
    RestartComputer { confirmation: Confirmation },
    ShutDownComputer { confirmation: Confirmation },
    QuitLotus,
    OpenNetworkSettings,
    OpenTimeSettings,
    ToggleAdvancedColor,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Confirmation {
    Required,
    AlreadyConfirmed,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct SystemActionOutcome {
    pub(super) advanced_color_changed: bool,
}

pub(super) fn execute_system_action(
    action: SystemAction,
    owner: WindowHandle,
) -> SystemActionOutcome {
    match action {
        SystemAction::Snip => {
            if let Err(error) = request_screen_clip() {
                super::shell_launch::report_failure("screen snipping", &error);
            }
            SystemActionOutcome::default()
        }
        SystemAction::OpenFiles => {
            run_launch(owner, "open your home folder", "%USERPROFILE%", None)
        }
        SystemAction::TaskManager => run_launch(
            owner,
            "open Task Manager",
            r"%SystemRoot%\System32\Taskmgr.exe",
            None,
        ),
        SystemAction::OpenQuickSettings => {
            run_launch(owner, "open Quick Settings", "ms-controlcenter:", None)
        }
        SystemAction::OpenAvailableNetworks => run_launch(
            owner,
            "show available networks",
            "ms-availablenetworks:",
            None,
        ),
        SystemAction::OpenVolumeMixer => run_launch(
            owner,
            "open the Windows volume mixer",
            r"%SystemRoot%\System32\sndvol.exe",
            None,
        ),
        SystemAction::ShowDesktop => {
            show_result(owner, lotus_windows::desktop::toggle(), "show the desktop")
        }
        SystemAction::SignOut => {
            lotus_windows::desktop::confirm_sign_out(owner);
            SystemActionOutcome::default()
        }
        SystemAction::LockComputer => {
            show_result(owner, lotus_windows::desktop::lock(), "lock Windows")
        }
        SystemAction::RestartComputer { confirmation } => {
            if matches!(confirmation, Confirmation::Required) && !confirm_restart(owner) {
                return SystemActionOutcome::default();
            }
            run_launch(owner, "restart Windows", "shutdown.exe", Some("/r /t 0"))
        }
        SystemAction::ShutDownComputer { confirmation } => {
            if matches!(confirmation, Confirmation::Required) && !confirm_shutdown(owner) {
                return SystemActionOutcome::default();
            }
            run_launch(owner, "shut down Windows", "shutdown.exe", Some("/s /t 0"))
        }
        SystemAction::QuitLotus => {
            request_exit(0);
            SystemActionOutcome::default()
        }
        SystemAction::OpenNetworkSettings => run_launch(
            owner,
            "open network settings",
            r"%SystemRoot%\System32\control.exe",
            Some("ncpa.cpl"),
        ),
        SystemAction::OpenTimeSettings => run_launch(
            owner,
            "open date and time settings",
            r"%SystemRoot%\System32\rundll32.exe",
            Some("shell32.dll,Control_RunDLL timedate.cpl"),
        ),
        SystemAction::ToggleAdvancedColor => {
            match lotus_windows::advanced_color::toggle(owner) {
                Ok(_) => SystemActionOutcome {
                    advanced_color_changed: true,
                },
                Err(error) => {
                    show_result::<(), _>(owner, Err(error), "open that system control")
                }
            }
        }
    }
}

fn run_launch(
    owner: WindowHandle,
    operation: &str,
    target: &str,
    arguments: Option<&str>,
) -> SystemActionOutcome {
    show_result(owner, launch_target(target, arguments), operation)
}

fn show_result<T, E>(
    owner: WindowHandle,
    result: Result<T, E>,
    operation: &str,
) -> SystemActionOutcome
where
    E: std::fmt::Display,
{
    if let Err(error) = result {
        show_error(
            owner,
            "Lotus",
            &format!("Lotus could not {operation}.\n\n{error}"),
        );
    }
    SystemActionOutcome::default()
}
