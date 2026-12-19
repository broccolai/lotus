//! Choose the desktop provider once. Search, Settings and dock actions derive
//! their behavior from the same live services.
use lotus_search::command::CommandSet;
use lotus_settings_protocol::DesktopMode;
use lotus_windows::WindowHandle;
use lotus_windows::desktop::{NotificationArea, ShowDesktop};
use lotus_windows::graphics::DeviceState;

use super::ModuleHost;
use crate::app::system_actions::{
    SystemAction, SystemActionOutcome, execute_system_action,
};
use crate::app::visuals::SystemStatusKind;
use crate::app::{AppError, Session};

pub(super) enum DesktopServices {
    Preview,
    Standalone {
        show_desktop: ShowDesktop,
        tray: NotificationArea,
    },
}

impl DesktopServices {
    pub(super) fn create(session: Session) -> Result<Self, AppError> {
        match session {
            Session::Setup | Session::Preview => Ok(Self::Preview),
            Session::Standalone => {
                // A shell may have appeared after the initial startup guard.
                if lotus_windows::desktop::dock_blocked() {
                    return Err(AppError::DesktopAlreadyRunning);
                }
                Ok(Self::Standalone {
                    show_desktop: ShowDesktop::default(),
                    tray: NotificationArea::create()?,
                })
            }
        }
    }

    fn native_flyouts(&self) -> bool {
        matches!(self, Self::Standalone { .. })
            && lotus_windows::desktop::host::Supervisor::inherited()
                .is_some_and(|host| host.has_native_flyouts())
    }

    pub(super) const fn tray(&self) -> Option<&NotificationArea> {
        match self {
            Self::Standalone { tray, .. } => Some(tray),
            Self::Preview => None,
        }
    }

    pub(super) const fn commands(&self) -> CommandSet {
        match self {
            Self::Standalone { .. } => CommandSet::Standalone,
            Self::Preview => CommandSet::Desktop,
        }
    }

    pub(super) const fn settings_mode(&self) -> DesktopMode {
        match self {
            Self::Standalone { .. } => DesktopMode::Standalone,
            Self::Preview => DesktopMode::Preview,
        }
    }
}

impl ModuleHost {
    pub(in crate::app) fn sync_task_activity(
        &mut self,
        dock: &mut crate::app::dock::DockRuntime,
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

    pub(in crate::app) fn toggle_desktop(&mut self) {
        if let DesktopServices::Standalone { show_desktop, .. } = &mut self.desktop {
            let view = self.applications.view();
            show_desktop.toggle(view.assignments().by_window.keys().copied());
        }
    }

    pub(super) fn activate_status(
        &mut self,
        kind: SystemStatusKind,
        owner: WindowHandle,
        graphics: &mut DeviceState,
    ) -> Result<SystemActionOutcome, AppError> {
        let action = match kind {
            SystemStatusKind::BackgroundApps => {
                if let DesktopServices::Standalone { tray, .. } = &self.desktop {
                    let point = NotificationArea::dock_anchor(owner)?;
                    self.context_menu.open_tray(point, tray, graphics)?;
                }
                return Ok(SystemActionOutcome::default());
            }
            SystemStatusKind::Volume if self.desktop.native_flyouts() => {
                SystemAction::OpenQuickSettings
            }
            SystemStatusKind::Network if self.desktop.native_flyouts() => {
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
