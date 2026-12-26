//! Choose the desktop provider once. Search, Settings and dock actions derive
//! their behavior from the same live services.

pub(crate) mod actions;
pub(crate) mod recovery;

use lotus_core::session::SessionProfile;
use lotus_search::command::CommandSet;
use lotus_settings_protocol::DesktopMode;
use lotus_windows::WindowHandle;
use lotus_windows::desktop::{NotificationArea, ShowDesktop};
use lotus_windows::graphics::DeviceState;

use crate::ShellRuntime;
use crate::desktop::actions::{SystemAction, SystemActionOutcome, execute_system_action};
use crate::error::AppError;
use crate::presentation::visuals::SystemStatusKind;

pub(super) enum DesktopServices {
    Preview,
    Shell {
        show_desktop: ShowDesktop,
        tray: NotificationArea,
    },
}

impl DesktopServices {
    pub(super) fn create(profile: SessionProfile) -> Result<Self, AppError> {
        if profile.integrates_shell() {
            // A shell may have appeared after the initial startup guard.
            if lotus_windows::desktop::dock_blocked() {
                return Err(AppError::DesktopAlreadyRunning);
            }
            Ok(Self::Shell {
                show_desktop: ShowDesktop::default(),
                tray: NotificationArea::create()?,
            })
        } else {
            Ok(Self::Preview)
        }
    }

    pub(super) const fn tray(&self) -> Option<&NotificationArea> {
        match self {
            Self::Shell { tray, .. } => Some(tray),
            Self::Preview => None,
        }
    }

    pub(super) const fn commands(&self) -> CommandSet {
        match self {
            Self::Shell { .. } => CommandSet::Standalone,
            Self::Preview => CommandSet::Desktop,
        }
    }

    pub(super) const fn settings_mode(&self) -> DesktopMode {
        match self {
            Self::Shell { .. } => DesktopMode::Shell,
            Self::Preview => DesktopMode::Preview,
        }
    }
}

impl ShellRuntime {
    pub(crate) fn sync_task_activity(
        &mut self,
        dock: &mut crate::features::dock::DockRuntime,
    ) -> bool {
        let Some(activity) = self
            .desktop
            .tray()
            .and_then(NotificationArea::take_activity)
        else {
            return false;
        };
        dock.update_activity(activity, &mut self.monitors)
    }

    pub(crate) fn minimize_all(&mut self) {
        if let DesktopServices::Shell { show_desktop, .. } = &mut self.desktop {
            let view = self.applications.view();
            show_desktop.minimize_all(view.assignments().by_window.keys().copied());
        }
    }

    pub(crate) fn undo_minimize_all(&mut self) {
        if let DesktopServices::Shell { show_desktop, .. } = &mut self.desktop {
            show_desktop.undo_minimize_all();
        }
    }

    pub(crate) fn toggle_desktop(&mut self) {
        if let DesktopServices::Shell { show_desktop, .. } = &mut self.desktop {
            let view = self.applications.view();
            show_desktop.toggle(view.assignments().by_window.keys().copied());
        }
    }

    pub(super) fn activate_status(
        &mut self,
        kind: SystemStatusKind,
        owner: WindowHandle,
        shift_held: bool,
        graphics: &mut DeviceState,
    ) -> Result<SystemActionOutcome, AppError> {
        if kind == SystemStatusKind::Volume
            && !shift_held
            && let Some(tray) = self.desktop.tray()
        {
            self.context_menu.open_controls(
                NotificationArea::dock_anchor(owner)?,
                tray,
                graphics,
            )?;
            return Ok(SystemActionOutcome::default());
        }
        let action = match kind {
            SystemStatusKind::BackgroundApps => {
                if let DesktopServices::Shell { tray, .. } = &self.desktop {
                    let point = NotificationArea::dock_anchor(owner)?;
                    self.context_menu
                        .open_tray(point, tray, shift_held, graphics)?;
                }
                return Ok(SystemActionOutcome::default());
            }
            SystemStatusKind::Volume if self.session.native_flyouts() => {
                SystemAction::OpenQuickSettings
            }
            SystemStatusKind::Network if self.session.native_flyouts() => {
                SystemAction::OpenAvailableNetworks
            }
            SystemStatusKind::Volume => SystemAction::OpenVolumeMixer,
            SystemStatusKind::Network => SystemAction::OpenNetworkSettings,
            SystemStatusKind::DateTime => SystemAction::OpenTimeSettings,
            SystemStatusKind::AdvancedColor => SystemAction::ToggleAdvancedColor,
        };
        Ok(execute_system_action(action, owner))
    }
}
