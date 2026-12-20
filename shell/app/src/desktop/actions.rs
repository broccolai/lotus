use lotus_windows::WindowHandle;
use lotus_windows::desktop::SystemCommand;
use lotus_windows::system::advanced_color;
use lotus_windows::system::dialog::{confirm_restart, confirm_shutdown, show_error};
use lotus_windows::window::interaction::request_exit;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SystemAction {
    OpenFiles,
    TaskManager,
    OpenQuickSettings,
    OpenAvailableNetworks,
    OpenVolumeMixer,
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
pub(crate) enum Confirmation {
    Required,
    AlreadyConfirmed,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct SystemActionOutcome {
    pub(crate) advanced_color_changed: bool,
}

pub(crate) fn execute_system_action(
    action: SystemAction,
    owner: WindowHandle,
) -> SystemActionOutcome {
    let (command, operation) = match action {
        SystemAction::Snip => (SystemCommand::ScreenClip, "open screen snipping"),
        SystemAction::OpenFiles => (SystemCommand::HomeFolder, "open your home folder"),
        SystemAction::TaskManager => (SystemCommand::TaskManager, "open Task Manager"),
        SystemAction::OpenQuickSettings => {
            (SystemCommand::QuickSettings, "open Quick Settings")
        }
        SystemAction::OpenAvailableNetworks => {
            (SystemCommand::AvailableNetworks, "show available networks")
        }
        SystemAction::OpenVolumeMixer => {
            (SystemCommand::VolumeMixer, "open the Windows volume mixer")
        }
        SystemAction::OpenNetworkSettings => {
            (SystemCommand::NetworkConnections, "open network settings")
        }
        SystemAction::OpenTimeSettings => {
            (SystemCommand::DateTime, "open date and time settings")
        }
        SystemAction::SignOut => {
            lotus_windows::desktop::confirm_sign_out(owner);
            return SystemActionOutcome::default();
        }
        SystemAction::LockComputer => {
            return show_result(owner, lotus_windows::desktop::lock(), "lock Windows");
        }
        SystemAction::RestartComputer { confirmation } => {
            if matches!(confirmation, Confirmation::Required) && !confirm_restart(owner) {
                return SystemActionOutcome::default();
            }
            (SystemCommand::Restart, "restart Windows")
        }
        SystemAction::ShutDownComputer { confirmation } => {
            if matches!(confirmation, Confirmation::Required) && !confirm_shutdown(owner) {
                return SystemActionOutcome::default();
            }
            (SystemCommand::ShutDown, "shut down Windows")
        }
        SystemAction::QuitLotus => {
            request_exit(0);
            return SystemActionOutcome::default();
        }
        SystemAction::ToggleAdvancedColor => {
            return match advanced_color::toggle(owner) {
                Ok(_) => SystemActionOutcome {
                    advanced_color_changed: true,
                },
                Err(error) => {
                    show_result::<(), _>(owner, Err(error), "open that system control")
                }
            };
        }
    };
    if let Err(error) = crate::applications::launch::launch_system(command, operation) {
        crate::applications::launch::report_failure(operation, &error);
    }
    SystemActionOutcome::default()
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
