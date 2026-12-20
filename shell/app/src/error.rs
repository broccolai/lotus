use lotus_core::settings::{SettingsDecodeError, SettingsStoreError};
use lotus_windows::assets::icon_hydrator::IconHydratorError;
use lotus_windows::graphics::{DeviceState, GraphicsDeviceHealth, SurfaceError};
use lotus_windows::system::startup::{RestartWaitError, StartupArgsError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error(
        "Start Lotus through lotus-shell.exe. For a rehearsal, use lotus-shell.exe --rehearse."
    )]
    SupervisorRequired,
    #[error("Lotus is already running or undergoing maintenance.")]
    ShellMaintenance,
    #[error(
        "Automatic updates are unavailable. Run Lotus Setup manually while Lotus is stopped."
    )]
    LegacyUpdateHandoff,
    #[error(
        "Lotus cannot start while another desktop shell is running. The current desktop was left untouched."
    )]
    DesktopAlreadyRunning,
    #[error(transparent)]
    Graphics(#[from] lotus_windows::graphics::GraphicsDeviceError),
    #[error("the newly created graphics device was unexpectedly unavailable")]
    GraphicsUnavailable,
    #[error(transparent)]
    Surface(#[from] SurfaceError),
    #[error("the dock cannot create a zero-sized composition surface")]
    ZeroSizedSurface,
    #[error("normalized dock settings could not produce a render scene")]
    InvalidScene,
    #[error("the application switcher could not produce a valid render scene")]
    InvalidSwitcherScene,
    #[error(transparent)]
    IconHydrator(#[from] IconHydratorError),
    #[error("the native launcher could not produce a valid render scene")]
    InvalidLauncherScene,
    #[error(
        "Could not open Lotus Settings. Reinstall Lotus or place the matching lotus-settings.exe beside lotus.exe."
    )]
    SettingsUnavailable,
    #[error("the native context menu could not produce a valid render scene")]
    InvalidContextMenuScene,
    #[error(transparent)]
    Native(#[from] lotus_windows::NativeError),
    #[error("GetMessageW failed")]
    MessageLoop,
    #[error("LOCALAPPDATA is unavailable; Lotus cannot locate its settings directory")]
    MissingLocalAppData,
    #[error(transparent)]
    SettingsDecode(#[from] SettingsDecodeError),
    #[error(transparent)]
    SettingsStore(#[from] SettingsStoreError),
    #[error("Lotus could not start its settings persistence worker: {0}")]
    SettingsPersistenceWorker(#[source] std::io::Error),
    #[error(transparent)]
    StartupArgs(#[from] StartupArgsError),
    #[error(transparent)]
    RestartWait(#[from] RestartWaitError),
}

impl AppError {
    pub(super) fn defer_for_graphics_recovery(&self, graphics: &mut DeviceState) -> bool {
        let recoverable = self.is_graphics_recoverable(graphics.health());
        if recoverable {
            self.mark_graphics_lost(graphics);
        }
        recoverable
    }

    fn is_graphics_recoverable(&self, health: GraphicsDeviceHealth) -> bool {
        match self {
            Self::Surface(SurfaceError::DeviceLost(_)) => true,
            Self::GraphicsUnavailable => health == GraphicsDeviceHealth::Lost,
            _ => false,
        }
    }

    pub(super) fn mark_graphics_lost(&self, graphics: &mut DeviceState) -> bool {
        match self {
            Self::Surface(SurfaceError::DeviceLost(loss)) => {
                graphics.mark_lost(*loss);
                true
            }
            _ => false,
        }
    }
}

#[derive(Debug, Error)]
pub(crate) enum RestartError {
    #[error("Lotus could not start its replacement process: {0}")]
    Start(#[from] std::io::Error),
}
