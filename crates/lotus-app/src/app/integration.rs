use std::time::{Duration, Instant};

use lotus_windows::appbar::{
    ShellIntegration, ShellIntegrationHealth, ShellRecoverySource,
};
use lotus_windows::graphics::DeviceState;
use lotus_windows::interaction::NativeMessage;
use lotus_windows::system_lifecycle::{
    SystemLifecycleEvent, SystemLifecycleHealth, SystemLifecycleObserver,
};
use lotus_windows::window::DockWindow;
use lotus_windows::window_tracker::WindowTracker;

use super::modules::ModuleHost;
use super::primary_dock::PrimaryDock;
use super::runtime::apply_fullscreen_visibility;
use super::{DockRuntime, Session};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum IntegrationRecoverySource {
    TaskbarCreated,
    Settings,
    DisplayChange,
    SystemResume,
    SessionUnlock,
    AppBarPositionChanged,
}

pub(super) enum IntegrationRecoveryOutcome {
    Disabled,
    Recovered,
    Degraded,
}

impl IntegrationRecoverySource {
    const fn diagnostic_name(self) -> &'static str {
        match self {
            Self::TaskbarCreated => "taskbar_created",
            Self::Settings => "settings",
            Self::DisplayChange => "display_change",
            Self::SystemResume => "system_resume",
            Self::SessionUnlock => "session_unlock",
            Self::AppBarPositionChanged => "appbar_position_changed",
        }
    }

    const fn shell_source(self) -> ShellRecoverySource {
        match self {
            Self::TaskbarCreated => ShellRecoverySource::TaskbarCreated,
            Self::Settings => ShellRecoverySource::Settings,
            Self::DisplayChange => ShellRecoverySource::DisplayChange,
            Self::SystemResume => ShellRecoverySource::SystemResume,
            Self::SessionUnlock => ShellRecoverySource::SessionUnlock,
            Self::AppBarPositionChanged => ShellRecoverySource::AppBarPositionChanged,
        }
    }
}

pub(super) struct IntegrationRecovery {
    explorer: Option<ShellIntegration>,
    work_areas: Option<lotus_windows::desktop::WorkAreas>,
    lifecycle: SystemLifecycleObserver,
    shell_effects_allowed: bool,
    last_maintenance: Option<Instant>,
}

pub(super) struct IntegrationRecoveryContext<'a> {
    pub(super) primary_dock: &'a mut PrimaryDock,
    pub(super) graphics: &'a mut DeviceState,
    pub(super) window_tracker: &'a mut WindowTracker,
    pub(super) dock_model: &'a mut DockRuntime,
    pub(super) auxiliary: &'a mut ModuleHost,
}

impl IntegrationRecovery {
    pub(super) fn new(
        settings: &lotus_core::settings::DockSettings,
        dock: &DockWindow,
        session: Session,
    ) -> Self {
        Self {
            work_areas: (session == Session::Standalone)
                .then(|| lotus_windows::desktop::WorkAreas::acquire(settings, dock))
                .flatten(),
            explorer: (session == Session::Desktop)
                .then(|| ShellIntegration::new(settings, dock)),
            lifecycle: SystemLifecycleObserver::register(dock.handle()),
            shell_effects_allowed: session.integrates_shell(),
            last_maintenance: None,
        }
    }

    pub(super) const fn owns_work_area(&self) -> bool {
        self.work_areas.is_some()
    }

    pub(super) const fn shell_effects_allowed(&self) -> bool {
        self.shell_effects_allowed
    }

    pub(super) fn requires_maintenance(&self) -> bool {
        self.explorer
            .as_ref()
            .is_some_and(ShellIntegration::requires_maintenance)
    }

    pub(super) fn report_ui_progress(&mut self, takeover_allowed: bool) {
        if let Some(explorer) = &mut self.explorer {
            explorer.report_ui_progress(takeover_allowed);
        }
    }

    pub(super) fn maintain(
        &mut self,
        settings: &lotus_core::settings::DockSettings,
        dock: &DockWindow,
    ) -> bool {
        if !self.requires_maintenance()
            || self
                .last_maintenance
                .is_some_and(|last| last.elapsed() < Duration::from_secs(1))
        {
            return false;
        }
        self.last_maintenance = Some(Instant::now());
        self.explorer
            .as_mut()
            .is_some_and(|explorer| explorer.maintain(settings, dock))
    }

    pub(super) fn recovery_source(
        &self,
        message: &NativeMessage,
        dock: &DockWindow,
    ) -> Option<IntegrationRecoverySource> {
        if !self.shell_effects_allowed {
            return None;
        }
        if let Some(explorer) = &self.explorer
            && let Some(source) =
                explorer.take_recovery_request(message.is_thread_message(), message.id())
        {
            return Some(match source {
                ShellRecoverySource::TaskbarCreated => {
                    IntegrationRecoverySource::TaskbarCreated
                }
                ShellRecoverySource::AppBarPositionChanged => {
                    IntegrationRecoverySource::AppBarPositionChanged
                }
                _ => unreachable!("only queued shell recovery sources are returned"),
            });
        }
        if message.target_window() != Some(dock.handle()) {
            return None;
        }
        let event = self.lifecycle.classify(message.id(), message.parameter())?;
        lotus_windows::diagnostics::record_diagnostic(
            "system_lifecycle.event",
            event.diagnostic_name(),
        );
        match event {
            // AppBar changes also broadcast SPI_SETWORKAREA. Rebuilding the
            // registrations here would recursively change the work area.
            SystemLifecycleEvent::WorkAreaChanged
                if self
                    .explorer
                    .as_ref()
                    .is_some_and(ShellIntegration::has_reservations) =>
            {
                Some(IntegrationRecoverySource::AppBarPositionChanged)
            }
            SystemLifecycleEvent::DisplayChanged
            | SystemLifecycleEvent::DpiChanged
            | SystemLifecycleEvent::WorkAreaChanged => {
                Some(IntegrationRecoverySource::DisplayChange)
            }
            SystemLifecycleEvent::Resumed => Some(IntegrationRecoverySource::SystemResume),
            SystemLifecycleEvent::SessionUnlocked => {
                Some(IntegrationRecoverySource::SessionUnlock)
            }
            SystemLifecycleEvent::Suspending | SystemLifecycleEvent::SessionLocked => None,
        }
    }

    pub(super) fn diagnostic_snapshot(
        &self,
        graphics: &DeviceState,
        auxiliary: &ModuleHost,
    ) -> String {
        let lifecycle = match self.lifecycle.health() {
            SystemLifecycleHealth::Healthy => "healthy",
            SystemLifecycleHealth::Degraded => "degraded",
        };
        let input = if auxiliary.input_healthy() {
            "healthy"
        } else {
            "degraded"
        };
        let tray = lotus_windows::tray::current_health()
            .map_or("not_initialized".to_owned(), |health| format!("{health:?}"));

        format!(
            "shell={:?}\nlifecycle={}\ngraphics={:?}\ntray={}\nmonitors={:?}\nmonitor_replicas={}\nmonitor_topology_generation={}\ninput={}",
            self.explorer.as_ref().map(ShellIntegration::health),
            lifecycle,
            graphics.health(),
            tray,
            auxiliary.monitor_integration_health(),
            auxiliary.monitor_replica_count(),
            auxiliary.monitor_topology_generation(),
            input,
        )
    }

    pub(super) fn recover(
        &mut self,
        source: IntegrationRecoverySource,
        context: &mut IntegrationRecoveryContext<'_>,
    ) -> IntegrationRecoveryOutcome {
        lotus_windows::diagnostics::record_diagnostic(
            "integration.recovery_requested",
            &format!("source={}", source.diagnostic_name()),
        );
        if !self.shell_effects_allowed {
            return IntegrationRecoveryOutcome::Disabled;
        }
        if source == IntegrationRecoverySource::AppBarPositionChanged
            && let Some(explorer) = self.explorer.as_mut()
        {
            explorer.recover(
                context.dock_model.settings(),
                context.primary_dock.window(),
                source.shell_source(),
            );
            context.primary_dock.invalidate();
            lotus_windows::diagnostics::record_diagnostic(
                "integration.appbar_position_reconciled",
                &format!("shell={:?}", explorer.health()),
            );
            return if explorer.health() == ShellIntegrationHealth::Degraded {
                IntegrationRecoveryOutcome::Degraded
            } else {
                IntegrationRecoveryOutcome::Recovered
            };
        }
        self.lifecycle.recover_registration();
        let mut degraded = false;
        if let Err(error) = context
            .primary_dock
            .window()
            .refresh_placement(context.dock_model.settings())
        {
            degraded = true;
            lotus_windows::diagnostics::record_error(
                "integration.primary_placement_failed",
                &error,
            );
        }
        if let Some(areas) = self.work_areas.as_mut() {
            areas.sync(context.dock_model.settings(), context.primary_dock.window());
        }
        let tray_health = if let Some(explorer) = self.explorer.as_mut() {
            explorer.recover(
                context.dock_model.settings(),
                context.primary_dock.window(),
                source.shell_source(),
            );
            degraded |= explorer.health() == ShellIntegrationHealth::Degraded;
            let health = lotus_windows::tray::recover();
            degraded |= health == lotus_windows::tray::TrayIntegrationHealth::Degraded;
            Some(health)
        } else {
            None
        };

        if context.graphics.poll() || context.graphics.lost().is_some() {
            if let Some(loss) = context.graphics.lost() {
                lotus_windows::diagnostics::record_diagnostic(
                    "graphics.loss_detected",
                    &loss.to_string(),
                );
            }
            degraded = true;
        }

        context.window_tracker.refresh_fullscreen();
        if let Err(error) = context.auxiliary.refresh_placement(
            context.primary_dock.window(),
            context.dock_model,
            context.graphics,
        ) {
            error.mark_graphics_lost(context.graphics);
            degraded = true;
            lotus_windows::diagnostics::record_error(
                "integration.auxiliary_placement_failed",
                &error,
            );
        }
        if let Err(error) = context.auxiliary.sync_monitor_docks(
            context.primary_dock.window(),
            context.dock_model,
            context.graphics,
            context.window_tracker,
        ) {
            error.mark_graphics_lost(context.graphics);
            degraded = true;
            lotus_windows::diagnostics::record_error(
                "integration.monitor_recovery_failed",
                &error,
            );
        }
        if let Err(error) = apply_fullscreen_visibility(
            context.primary_dock,
            context.window_tracker,
            context.dock_model,
            context.auxiliary,
        ) {
            degraded = true;
            lotus_windows::diagnostics::record_error(
                "integration.presentation_recovery_failed",
                &error,
            );
        }

        context.primary_dock.invalidate();
        context.auxiliary.invalidate_surfaces();
        self.record_recovery_outcome(source, context, degraded, tray_health)
    }

    fn record_recovery_outcome(
        &self,
        source: IntegrationRecoverySource,
        context: &IntegrationRecoveryContext<'_>,
        mut degraded: bool,
        tray_health: Option<lotus_windows::tray::TrayIntegrationHealth>,
    ) -> IntegrationRecoveryOutcome {
        let lifecycle_health = match self.lifecycle.health() {
            SystemLifecycleHealth::Healthy => "healthy",
            SystemLifecycleHealth::Degraded => {
                degraded = true;
                "degraded"
            }
        };
        let input_health = if context.auxiliary.input_healthy() {
            "healthy"
        } else {
            degraded = true;
            "degraded"
        };
        lotus_windows::diagnostics::record_diagnostic(
            if degraded {
                "integration.recovery_degraded"
            } else {
                "integration.recovery_succeeded"
            },
            &format!(
                "source={} shell={:?} lifecycle={} graphics={:?} tray={:?} monitors={:?} replicas={} topology={} input={}",
                source.diagnostic_name(),
                self.explorer.as_ref().map(ShellIntegration::health),
                lifecycle_health,
                context.graphics.health(),
                tray_health,
                context.auxiliary.monitor_integration_health(),
                context.auxiliary.monitor_replica_count(),
                context.auxiliary.monitor_topology_generation(),
                input_health,
            ),
        );
        if degraded {
            IntegrationRecoveryOutcome::Degraded
        } else {
            IntegrationRecoveryOutcome::Recovered
        }
    }
}
