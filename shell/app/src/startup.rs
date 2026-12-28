use std::io::Read;
use std::rc::Rc;
use std::time::{Duration, Instant};

use lotus_windows::applications::window_tracker::WindowTracker;
use lotus_windows::desktop::host::{self, Supervisor};
use lotus_windows::diagnostics::responsiveness::METRICS;
use lotus_windows::graphics::DeviceState;
use lotus_windows::system::startup::parse_startup_args;
use lotus_windows::window::DockWindow;
use lotus_windows::window::dpi::enable_per_monitor_v2;

use crate::ShellRuntime;
use crate::applications::ApplicationServices;
use crate::desktop::recovery;
use crate::error::AppError;
use crate::features::dock::DockRuntime;
use crate::features::dock::primary::PrimaryDock;
use crate::features::search::usage::UsageHistory;
use crate::lifecycle::ShellServices;
use crate::message_loop::{RuntimeServices, run_message_loop};
use crate::presentation::frame::flush_frame;
use crate::presentation::layout;
use crate::settings::persistence::SettingsPersistence;

mod profile;

struct InitialWindows<'a> {
    primary_dock: &'a mut PrimaryDock,
    dock_model: &'a mut DockRuntime,
    graphics: &'a mut DeviceState,
    window_tracker: &'a WindowTracker,
    shell: &'a mut ShellRuntime,
}

struct StartupPhases {
    started: Instant,
    checkpoint: Instant,
    settings: Duration,
    device: Duration,
    desktop_wait: Duration,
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
            device: Duration::ZERO,
            desktop_wait: Duration::ZERO,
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

    fn create_device(&mut self) -> Result<DeviceState, AppError> {
        let device = DeviceState::create();
        let elapsed = self.complete();
        self.device += elapsed;
        Ok(device?)
    }

    fn record_after_first_frame(self, first_frame: Duration) {
        lotus_windows::diagnostics::record_diagnostic(
            "startup.cold_boot",
            &format!(
                "settings_ms={} graphics_window_ms={} initial_window_tracking_ms={} dock_model_ms={} auxiliary_windows_ms={} shell_integration_ms={} work_area_ms={} lifecycle_registration_ms={} placement_ms={} input_surfaces_ms={} first_frame_ms={} total_ms={} device_ms={} desktop_wait_ms={}",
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
                self.device.as_millis(),
                self.desktop_wait.as_millis(),
            ),
        );
    }
}

fn prepare_launch(
    phases: &mut StartupPhases,
) -> Result<Option<(profile::Launch, Option<DeviceState>)>, AppError> {
    let mut args = std::env::args_os().skip(1).peekable();
    let preparing = args.next_if(|arg| arg == "--prepare-graphics").is_some();
    if preparing
        && (args.len() != 1 || args.peek().is_none_or(|arg| arg != "--standalone-shell"))
    {
        return Err(AppError::SupervisorRequired);
    }
    let startup = parse_startup_args(args)?;
    let prepared = if preparing {
        let supervisor = Supervisor::inherited()
            .filter(Supervisor::active_sign_in)
            .ok_or(AppError::SupervisorRequired)?;
        phases.settings = phases.complete();
        // This is the only speculative work. In particular, don't acquire the
        // instance, read settings, create HWNDs or start input before release.
        let graphics = phases.create_device();
        let mut release = [0];
        if std::io::stdin().read_exact(&mut release).is_err() || release != [1] {
            return Ok(None);
        }
        if !supervisor.active_sign_in() || host::ending_session() {
            return Err(AppError::DesktopAlreadyRunning);
        }
        phases.desktop_wait = phases.complete();
        graphics
            .ok()
            .filter(|state| state.ready().is_some_and(|device| device.loss().is_none()))
    } else {
        None
    };
    Ok(profile::prepare(&startup)?.map(|launch| (launch, prepared)))
}

pub(super) fn run() -> Result<(), AppError> {
    let mut startup_phases = StartupPhases::start();
    // Declared before native services so their COM objects drop before the STA.
    let _apartment = lotus_windows::com::SingleThreadedApartment::enter()?;
    enable_per_monitor_v2()?;
    let Some((
        profile::Launch {
            instance: _instance,
            session,
            open_settings,
            open_onboarding,
            diagnostic_lease: _diagnostic_lease,
            settings,
            store: settings_store,
            post_install_health,
        },
        prepared,
    )) = prepare_launch(&mut startup_phases)?
    else {
        return Ok(());
    };

    let settings_persistence = SettingsPersistence::new(settings_store)?;
    let usage_store = UsageHistory::new(settings_persistence.directory());
    let usage = usage_store.load().unwrap_or_default();
    let settings_elapsed = startup_phases.complete();
    startup_phases.settings += settings_elapsed;
    let mut graphics = prepared.map_or_else(|| startup_phases.create_device(), Ok)?;
    // The native handle supplies monitor DPI. Allocate graphics buffers only
    // after the model has measured the dock at that DPI.
    let window = DockWindow::create(&settings)?;
    let mut primary_dock;
    startup_phases.graphics_window = startup_phases.device + startup_phases.complete();
    let mut window_tracker = WindowTracker::start(session.mode())?;
    startup_phases.initial_window_tracking = startup_phases.complete();
    let applications = ApplicationServices::new(&window_tracker, &settings)?;
    let settings = Rc::new(settings);
    let mut dock_model = DockRuntime::new(
        window.handle(),
        Rc::clone(&settings),
        window_tracker.current_windows(),
        applications.view(),
        window.dpi(),
        window.surface().drag_threshold(),
    )?;
    startup_phases.dock_model = startup_phases.complete();

    primary_dock = PrimaryDock::create(&graphics, window, &dock_model)?;
    let surface_creation = startup_phases.complete();
    startup_phases.graphics_window += surface_creation;
    dock_model.attach_icon_hydrator(applications.dock_icon_client());
    let mut shell = ShellRuntime::create(
        primary_dock.window(),
        ShellServices {
            persistence: settings_persistence,
            settings,
            usage,
            usage_store,
            applications,
        },
        session,
    )?;
    startup_phases.auxiliary_windows = startup_phases.complete();
    lotus_windows::diagnostics::record_diagnostic(
        "startup.integration",
        "acquiring work area",
    );
    let work_areas = if shell.session.profile.integrates_shell() {
        lotus_windows::desktop::WorkAreas::acquire(
            shell.preferences(),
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
    let mut integration = recovery::IntegrationRecovery::new(
        work_areas,
        primary_dock.window(),
        shell.session.profile,
    );
    startup_phases.lifecycle_registration = startup_phases.complete();

    // Initial placement reads the foreground display directly. There is no
    // previous presentation key to invalidate with a tracker refresh yet.
    let mut initial_windows = InitialWindows {
        primary_dock: &mut primary_dock,
        dock_model: &mut dock_model,
        graphics: &mut graphics,
        window_tracker: &window_tracker,
        shell: &mut shell,
    };

    prepare_initial_windows(open_settings, &mut initial_windows)?;
    startup_phases.placement = startup_phases.complete();
    shell.prepare_input_presentations(
        primary_dock.window(),
        dock_model.items(),
        &mut graphics,
    );
    startup_phases.input_surfaces = startup_phases.complete();
    let first_frame_started = Instant::now();
    flush_frame(
        &mut primary_dock,
        &mut graphics,
        &mut dock_model,
        &mut shell,
        lotus_ui::frame::FrameTrigger::Changes,
    )?;
    startup_phases.record_after_first_frame(first_frame_started.elapsed());
    let mut runtime = RuntimeServices {
        open_onboarding,
        post_install_health,
        integration: &mut integration,
    };
    let result = run_message_loop(
        &mut runtime,
        &mut primary_dock,
        &mut graphics,
        &mut window_tracker,
        &mut dock_model,
        &mut shell,
    );
    METRICS.capture_process_resources();
    result
}

fn prepare_initial_windows(
    open_settings: bool,
    windows: &mut InitialWindows<'_>,
) -> Result<(), AppError> {
    windows.shell.sync_status(
        windows.primary_dock.window(),
        windows.dock_model,
        windows.graphics,
    )?;
    windows.shell.sync_monitor_docks(
        windows.primary_dock.window(),
        windows.dock_model,
        windows.graphics,
        windows.window_tracker,
    )?;

    if windows.shell.session.profile.integrates_shell() {
        layout::apply_fullscreen_visibility(
            windows.primary_dock,
            windows.dock_model,
            windows.window_tracker,
            windows.shell,
        )?;
    }
    if open_settings {
        windows.shell.open_settings();
    }
    Ok(())
}
