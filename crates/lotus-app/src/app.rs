mod activation;
mod applications;
mod auto_hide;
mod context_menu;
mod dock;
mod icon_override;
mod integration;
mod launcher;
mod media;
mod modules;
mod monitors;
mod primary_dock;
mod runtime;
mod search_usage;
mod settings_persistence;
mod shell_launch;
mod startup;
mod status;
mod surface_render;
mod switcher;
mod system_actions;
mod theme;
mod visuals;

#[repr(u32)]
#[derive(Clone, Copy)]
pub(super) enum PresentationSurface {
    Dock = 0,
    Launcher = 1,
    ContextMenu = 2,
    Switcher = 4,
    Status = 5,
    Monitors = 6,
}

impl PresentationSurface {
    pub(super) const fn bit(self) -> u32 {
        1 << self as u32
    }
}

use std::time::{Duration, Instant};

use applications::ApplicationServices;
use dock::DockRuntime;
use lotus_core::settings::{DockSettings, SettingsDecodeError, SettingsStoreError};
use lotus_windows::dpi::enable_per_monitor_v2;
use lotus_windows::graphics::{DeviceState, GraphicsDeviceHealth, SurfaceError};
use lotus_windows::startup::{RestartWaitError, StartupArgsError, StartupMode};
use lotus_windows::window::DockWindow;
use lotus_windows::window_tracker::WindowTracker;
use modules::{ModuleHost, ModuleHostServices};
use primary_dock::PrimaryDock;
use runtime::{flush_frame, run_message_loop};
use search_usage::SearchUsageStore;
use settings_persistence::SettingsPersistence;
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
        "The standalone experiment requires a test session without a desktop shell. The current desktop was left untouched."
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
    IconHydrator(#[from] lotus_windows::icon_hydrator::IconHydratorError),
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
enum RestartError {
    #[error("Lotus could not start its replacement process: {0}")]
    Start(#[from] std::io::Error),
}

/// Fixed for this process. Completing initial setup starts a fresh desktop session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Session {
    Setup,
    Preview,
    Standalone,
}

impl Session {
    const fn new(mode: StartupMode, onboarding_required: bool) -> Self {
        if matches!(mode, StartupMode::StandaloneShell) {
            Self::Standalone
        } else if onboarding_required {
            Self::Setup
        } else {
            Self::Preview
        }
    }

    const fn integrates_shell(self) -> bool {
        matches!(self, Self::Standalone)
    }

    fn auto_hide(self, settings: &DockSettings) -> bool {
        self.integrates_shell() && settings.auto_hide_dock
    }
}

struct RuntimeServices<'a> {
    settings_persistence: SettingsPersistence,
    post_install_health: Option<lotus_windows::update::PostInstallHealthCheck>,
    session: Session,
    startup_mode: StartupMode,
    integration: &'a mut integration::IntegrationRecovery,
}

struct InitialWindows<'a> {
    primary_dock: &'a mut PrimaryDock,
    dock_model: &'a mut DockRuntime,
    graphics: &'a mut DeviceState,
    window_tracker: &'a WindowTracker,
    auxiliary: &'a mut ModuleHost,
}

struct StartupPhases {
    started: Instant,
    checkpoint: Instant,
    settings: Duration,
    graphics_window: Duration,
    initial_window_tracking: Duration,
    dock_model: Duration,
    auxiliary_windows: Duration,
    work_area: Duration,
    lifecycle_registration: Duration,
    placement: Duration,
    input_surfaces: Duration,
}

impl StartupPhases {
    fn start() -> Self {
        let started = Instant::now();
        Self {
            started,
            checkpoint: started,
            settings: Duration::ZERO,
            graphics_window: Duration::ZERO,
            initial_window_tracking: Duration::ZERO,
            dock_model: Duration::ZERO,
            auxiliary_windows: Duration::ZERO,
            work_area: Duration::ZERO,
            lifecycle_registration: Duration::ZERO,
            placement: Duration::ZERO,
            input_surfaces: Duration::ZERO,
        }
    }

    fn complete(&mut self) -> Duration {
        let now = Instant::now();
        let elapsed = now - self.checkpoint;
        self.checkpoint = now;
        elapsed
    }

    fn record_after_first_frame(self, first_frame: Duration) {
        lotus_windows::diagnostics::record_diagnostic(
            "startup.cold_boot",
            &format!(
                "settings_ms={} graphics_window_ms={} initial_window_tracking_ms={} dock_model_ms={} auxiliary_windows_ms={} shell_integration_ms={} work_area_ms={} lifecycle_registration_ms={} placement_ms={} input_surfaces_ms={} first_frame_ms={} total_ms={}",
                self.settings.as_millis(),
                self.graphics_window.as_millis(),
                self.initial_window_tracking.as_millis(),
                self.dock_model.as_millis(),
                self.auxiliary_windows.as_millis(),
                (self.work_area + self.lifecycle_registration).as_millis(),
                self.work_area.as_millis(),
                self.lifecycle_registration.as_millis(),
                self.placement.as_millis(),
                self.input_surfaces.as_millis(),
                first_frame.as_millis(),
                self.started.elapsed().as_millis(),
            ),
        );
    }
}

pub fn run() -> Result<(), AppError> {
    let mut startup_phases = StartupPhases::start();
    // Declared before native services so their COM objects drop before the STA.
    let _apartment = lotus_windows::com::SingleThreadedApartment::enter()?;
    enable_per_monitor_v2()?;
    let Some(startup::Launch {
        instance: _instance,
        mode: startup_mode,
        session,
        open_settings,
        diagnostic_lease: _diagnostic_lease,
        settings,
        store: settings_store,
        post_install_health,
    }) = startup::prepare()?
    else {
        return Ok(());
    };

    let settings_persistence = SettingsPersistence::new(settings_store)?;
    let usage_store = SearchUsageStore::new(settings_persistence.directory());
    let usage = usage_store.load().unwrap_or_default();
    startup_phases.settings = startup_phases.complete();
    let mut graphics = DeviceState::create()?;
    // The native handle supplies monitor DPI. Allocate graphics buffers only
    // after the model has measured the dock at that DPI.
    let window = DockWindow::create(&settings)?;
    let mut primary_dock;
    startup_phases.graphics_window = startup_phases.complete();
    let mut window_tracker = WindowTracker::start(startup_mode)?;
    startup_phases.initial_window_tracking = startup_phases.complete();
    let applications = ApplicationServices::new(
        window_tracker.current_windows(),
        &settings,
        window_tracker.window_revision(),
    )?;
    let mut dock_model = DockRuntime::new(
        window.handle(),
        settings,
        window_tracker.current_windows(),
        applications.view(),
        window.dpi(),
        window.drag_threshold(),
    )?;
    startup_phases.dock_model = startup_phases.complete();

    primary_dock = PrimaryDock::create(&graphics, window, &dock_model)?;
    let surface_creation = startup_phases.complete();
    startup_phases.graphics_window += surface_creation;
    let mut auxiliary = ModuleHost::create(
        primary_dock.window(),
        &mut dock_model,
        ModuleHostServices {
            usage,
            usage_store,
            applications,
        },
        session,
        startup_mode.allows_update_operations(),
    )?;
    startup_phases.auxiliary_windows = startup_phases.complete();
    lotus_windows::diagnostics::record_diagnostic(
        "startup.integration",
        "acquiring work area",
    );
    let work_areas = if session == Session::Standalone {
        lotus_windows::desktop::WorkAreas::acquire(
            dock_model.settings(),
            primary_dock.window(),
        )
    } else {
        None
    };
    startup_phases.work_area = startup_phases.complete();
    lotus_windows::diagnostics::record_diagnostic(
        "startup.integration",
        "registering lifecycle",
    );
    let mut integration =
        integration::IntegrationRecovery::new(work_areas, primary_dock.window(), session);
    startup_phases.lifecycle_registration = startup_phases.complete();

    // Initial placement reads the foreground display directly. There is no
    // previous presentation key to invalidate with a tracker refresh yet.
    let mut initial_windows = InitialWindows {
        primary_dock: &mut primary_dock,
        dock_model: &mut dock_model,
        graphics: &mut graphics,
        window_tracker: &window_tracker,
        auxiliary: &mut auxiliary,
    };

    prepare_initial_windows(open_settings, session, &mut initial_windows)?;
    startup_phases.placement = startup_phases.complete();
    auxiliary.prepare_input_presentations(
        primary_dock.window(),
        &dock_model,
        &mut graphics,
    );
    startup_phases.input_surfaces = startup_phases.complete();
    let first_frame_started = Instant::now();
    flush_frame(
        &mut primary_dock,
        &mut graphics,
        &mut dock_model,
        &mut auxiliary,
        lotus_ui::frame::FrameTrigger::Changes,
    )?;
    startup_phases.record_after_first_frame(first_frame_started.elapsed());
    let mut runtime = RuntimeServices {
        settings_persistence,
        post_install_health,
        session,
        startup_mode,
        integration: &mut integration,
    };
    let result = run_message_loop(
        &mut runtime,
        &mut primary_dock,
        &mut graphics,
        &mut window_tracker,
        &mut dock_model,
        &mut auxiliary,
    );
    lotus_windows::responsiveness::METRICS.capture_process_resources();
    result
}

fn prepare_initial_windows(
    open_settings: bool,
    session: Session,
    windows: &mut InitialWindows<'_>,
) -> Result<(), AppError> {
    if session == Session::Setup {
        let _changed = windows.primary_dock.window().set_visible(false);
        windows.auxiliary.set_status_visible(false);
        return windows
            .auxiliary
            .open_onboarding(windows.dock_model.settings());
    }

    windows.auxiliary.sync_status(
        windows.primary_dock.window(),
        windows.dock_model,
        windows.graphics,
    )?;
    windows.auxiliary.sync_monitor_docks(
        windows.primary_dock.window(),
        windows.dock_model,
        windows.graphics,
        windows.window_tracker,
    )?;

    if session.integrates_shell() {
        runtime::apply_fullscreen_visibility(
            windows.primary_dock,
            windows.window_tracker,
            windows.dock_model,
            windows.auxiliary,
        )?;
    }
    if open_settings {
        windows.auxiliary.open_settings(windows.dock_model);
    }
    Ok(())
}
