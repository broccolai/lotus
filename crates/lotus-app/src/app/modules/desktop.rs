//! Choose the desktop provider once. Search, Settings and dock actions derive
//! their behavior from the same live services.
use lotus_search::command::CommandSet;
use lotus_settings_protocol::DesktopMode;
use lotus_windows::WindowHandle;
use lotus_windows::desktop::{NotificationArea, StandaloneDesktop};
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::SignedPoint;

use super::ModuleHost;
use crate::app::system_actions::{
    SystemAction, SystemActionOutcome, execute_system_action,
};
use crate::app::visuals::SystemStatusKind;
use crate::app::{AppError, Session};

pub(super) enum DesktopServices {
    Explorer,
    Preview,
    Standalone {
        desktop: StandaloneDesktop,
        tray: NotificationArea,
    },
}

impl DesktopServices {
    pub(super) fn create(session: Session) -> Result<Self, AppError> {
        match session {
            Session::Desktop => Ok(Self::Explorer),
            Session::Setup | Session::Preview => Ok(Self::Preview),
            Session::Standalone => {
                // A shell may have appeared after the initial startup guard.
                if lotus_windows::desktop::shell_present() {
                    return Err(AppError::DesktopAlreadyRunning);
                }
                Ok(Self::Standalone {
                    desktop: StandaloneDesktop::default(),
                    tray: NotificationArea::create()?,
                })
            }
        }
    }

    pub(super) const fn tray(&self) -> Option<&NotificationArea> {
        match self {
            Self::Standalone { tray, .. } => Some(tray),
            Self::Explorer | Self::Preview => None,
        }
    }

    pub(super) const fn commands(&self) -> CommandSet {
        match self {
            Self::Standalone { .. } => CommandSet::Standalone,
            Self::Explorer | Self::Preview => CommandSet::Desktop,
        }
    }

    pub(super) const fn settings_mode(&self) -> DesktopMode {
        match self {
            Self::Standalone { .. } => DesktopMode::Standalone,
            Self::Explorer => DesktopMode::Explorer,
            Self::Preview => DesktopMode::Preview,
        }
    }
}

impl ModuleHost {
    pub(in crate::app) fn toggle_desktop(&mut self, owner: WindowHandle) {
        if let DesktopServices::Standalone { desktop, .. } = &mut self.desktop {
            let view = self.applications.view();
            desktop.toggle(view.assignments().by_window.keys().copied());
        } else {
            execute_system_action(SystemAction::ShowDesktop, owner);
        }
    }

    pub(super) fn activate_status(
        &mut self,
        kind: SystemStatusKind,
        owner: WindowHandle,
        anchor: Option<SignedPoint>,
        graphics: &mut DeviceState,
    ) -> Result<SystemActionOutcome, AppError> {
        let action = match &self.desktop {
            DesktopServices::Standalone { tray, .. } => match kind {
                SystemStatusKind::BackgroundApps => {
                    let point =
                        anchor.unwrap_or_else(|| NotificationArea::dock_anchor(owner));
                    self.context_menu.open_tray(point, tray, graphics)?;
                    return Ok(SystemActionOutcome::default());
                }
                SystemStatusKind::Volume => SystemAction::OpenVolumeMixer,
                SystemStatusKind::Network => SystemAction::OpenNetworkSettings,
                SystemStatusKind::DateTime => SystemAction::OpenTimeSettings,
                SystemStatusKind::AdvancedColor => {
                    SystemAction::ActivateStatus { kind, anchor }
                }
            },
            DesktopServices::Explorer | DesktopServices::Preview => {
                SystemAction::ActivateStatus { kind, anchor }
            }
        };
        Ok(execute_system_action(action, owner))
    }
}
