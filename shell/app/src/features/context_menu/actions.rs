use std::path::Path;

use lotus_windows::WindowHandle;
use lotus_windows::applications::activation::reveal_in_file_explorer;
use lotus_windows::graphics::DeviceState;
use lotus_windows::system::dialog::show_error;

use crate::ShellRuntime;
use crate::applications::activation;
use crate::desktop::actions::{Confirmation, SystemAction, execute_system_action};
use crate::error::AppError;
use crate::features::dock::DockRuntime;
use crate::presentation::visuals::{
    AppMenuAction, ContextMenuAction, PopupAction, PowerAction,
};
use crate::settings::persistence::SettingsSaveReason;

impl ShellRuntime {
    pub(super) fn execute_popup_action(
        &mut self,
        action: PopupAction,
        owner: WindowHandle,
        graphics: &mut DeviceState,
        dock_model: &mut DockRuntime,
    ) -> Result<(), AppError> {
        match action {
            PopupAction::Control(control) => {
                self.execute_control(control);
            }
            PopupAction::Tray {
                token,
                icon_bounds,
                gesture,
            } => {
                let result = self.desktop.tray().map(|tray| {
                    tray.activate(token, gesture, self.context_menu.handle(), icon_bounds)
                });
                let _ = self.context_menu.hide();
                if let Some(Err(error)) = result {
                    lotus_windows::diagnostics::record_error("tray.activate", &error);
                    show_error(
                        owner,
                        "Lotus",
                        &format!("Lotus could not notify that application.\n\n{error}"),
                    );
                }
            }
            PopupAction::System(ContextMenuAction::OpenSettings) => {
                self.open_settings();
            }
            PopupAction::System(ContextMenuAction::RequestShutdown) => {
                self.context_menu.open_power(graphics)?;
            }
            PopupAction::System(ContextMenuAction::QuitLotus) => {
                execute_system_action(SystemAction::QuitLotus, owner);
            }
            PopupAction::Power(action) => {
                execute_power_action(action, owner);
            }
            PopupAction::App { action, identity } => {
                if let AppMenuAction::Recent { generation, index } = action {
                    self.context_menu
                        .select_recent(dock_model, &identity, generation, index);
                    return Ok(());
                }
                let Some(source_index) = dock_model.source_index(&identity) else {
                    lotus_windows::diagnostics::record_diagnostic(
                        "activation.app_menu_source_absent",
                        "application context-menu source disappeared before its action ran",
                    );
                    return Ok(());
                };
                self.execute_app_menu_action(action, source_index, owner, dock_model);
            }
            PopupAction::Activate(key) => match activation::activate_exact(key) {
                Ok(outcome) => {
                    if let Some(window) = outcome.focused_key()
                        && let Some(source_index) = dock_model.source_index_for_key(window)
                    {
                        dock_model.record_window_activation(source_index, window);
                    }
                    if matches!(outcome, activation::ActivationOutcome::ForegroundDenied) {
                        lotus_windows::diagnostics::record_diagnostic(
                            "activation.popup_foreground_denied",
                            "Windows denied a picker foreground request",
                        );
                    }
                }
                Err(error) => {
                    lotus_windows::diagnostics::record_error(
                        "activation.popup_window",
                        &error,
                    );
                    show_error(
                        owner,
                        "Lotus",
                        &format!("Lotus could not activate that window.\n\n{error}"),
                    );
                }
            },
            PopupAction::CloseWindow(key) => {
                if let Err(error) = activation::request_close(key, false) {
                    lotus_windows::diagnostics::record_error(
                        "activation.popup_close",
                        &error,
                    );
                    show_error(
                        owner,
                        "Lotus",
                        &format!("Lotus could not close that window.\n\n{error}"),
                    );
                }
            }
            PopupAction::OpenFileLocation(path) => {
                match reveal_in_file_explorer(Path::new(&path)) {
                    Ok(_) => self.hide_launcher(),
                    Err(error) => {
                        lotus_windows::diagnostics::record_error(
                            "activation.open_file_location",
                            &error,
                        );
                        show_error(
                            owner,
                            "Lotus Search",
                            &format!(
                                "Lotus could not open that application's location.\n\n{error}"
                            ),
                        );
                    }
                }
            }
        }
        Ok(())
    }

    fn execute_app_menu_action(
        &mut self,
        action: AppMenuAction,
        source_index: usize,
        owner: WindowHandle,
        dock_model: &mut DockRuntime,
    ) {
        match action {
            AppMenuAction::Recent { .. } => unreachable!("handled before menu dismissal"),
            AppMenuAction::Open => dock_model.open_new(source_index, owner),
            AppMenuAction::RestoreGroup(windows) => {
                if let Some(item) = dock_model.item(source_index) {
                    super::restore_group::restore(item, &windows);
                }
            }
            AppMenuAction::RestorePlacement(key) => {
                if let Some(item) = dock_model.item(source_index)
                    && matches!(item.windows.as_slice(), [window] if window.key() == key)
                {
                    self.context_menu.placements.restore(key);
                }
            }
            AppMenuAction::CustomizeIcon => {
                if let Some(item) = dock_model.item(source_index) {
                    self.open_application_icon_manager(item);
                }
            }

            AppMenuAction::SetPinned(pinned) => {
                let settings = dock_model.prepare_pinned(source_index, pinned);
                if let Some(settings) = settings
                    && let Err(error) = self
                        .persistence
                        .request_save(SettingsSaveReason::Pin, settings)
                {
                    show_error(owner, "Lotus", error.message());
                }
            }

            AppMenuAction::Close { windows, force } => {
                let Some(item) = dock_model.item(source_index) else {
                    return;
                };
                // A menu stays open across tracker refreshes. Never expand its targets.
                for &key in windows.iter() {
                    if !item.windows.iter().any(|window| window.key() == key) {
                        continue;
                    }
                    if let Err(error) = activation::request_close(key, force) {
                        let (event, verb) = if force {
                            ("activation.app_menu_force_close", "force close")
                        } else {
                            ("activation.app_menu_close", "close")
                        };
                        lotus_windows::diagnostics::record_error(event, &error);
                        show_error(
                            owner,
                            "Lotus",
                            &format!("Lotus could not {verb} that window.\n\n{error}"),
                        );
                        break;
                    }
                }
            }
        }
    }
}

fn execute_power_action(action: PowerAction, owner: WindowHandle) {
    let action = match action {
        PowerAction::SignOut => SystemAction::SignOut,
        PowerAction::Lock => SystemAction::LockComputer,
        PowerAction::Restart => SystemAction::RestartComputer {
            confirmation: Confirmation::AlreadyConfirmed,
        },
        PowerAction::ShutDown => SystemAction::ShutDownComputer {
            confirmation: Confirmation::AlreadyConfirmed,
        },
        PowerAction::Cancel => return,
    };
    execute_system_action(action, owner);
}
