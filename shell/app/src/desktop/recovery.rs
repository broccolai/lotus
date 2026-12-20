use lotus_core::session::SessionProfile;
use lotus_windows::applications::window_tracker::WindowTracker;
use lotus_windows::graphics::DeviceState;
use lotus_windows::system::lifecycle::{
    SystemLifecycleEvent, SystemLifecycleHealth, SystemLifecycleObserver,
};
use lotus_windows::window::DockWindow;
use lotus_windows::window::interaction::NativeMessage;

use crate::ShellRuntime;
use crate::features::dock::DockRuntime;
use crate::features::dock::primary::PrimaryDock;
use crate::presentation::layout::apply_fullscreen_visibility;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum IntegrationRecoverySource {
    Settings,
    DisplayChange,
    SystemResume,
    SessionUnlock,
}

pub(crate) enum IntegrationRecoveryOutcome {
    Disabled,
    Recovered,
    Degraded,
}

impl IntegrationRecoverySource {
    const fn diagnostic_name(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::DisplayChange => "display_change",
            Self::SystemResume => "system_resume",
            Self::SessionUnlock => "session_unlock",
        }
    }
}

pub(crate) struct IntegrationRecovery {
    work_areas: Option<lotus_windows::desktop::WorkAreas>,
    lifecycle: SystemLifecycleObserver,
    shell_effects_allowed: bool,
}

pub(crate) struct IntegrationRecoveryContext<'a> {
    pub(crate) primary_dock: &'a mut PrimaryDock,
    pub(crate) graphics: &'a mut DeviceState,
    pub(crate) window_tracker: &'a mut WindowTracker,
    pub(crate) dock_model: &'a mut DockRuntime,
    pub(crate) shell: &'a mut ShellRuntime,
}

impl IntegrationRecovery {
    pub(crate) fn new(
        work_areas: Option<lotus_windows::desktop::WorkAreas>,
        dock: &DockWindow,
        profile: SessionProfile,
    ) -> Self {
        Self {
            work_areas,
            lifecycle: SystemLifecycleObserver::register(dock.handle()),
            shell_effects_allowed: profile.integrates_shell(),
        }
    }

    pub(crate) const fn owns_work_area(&self) -> bool {
        self.work_areas.is_some()
    }

    pub(crate) const fn shell_effects_allowed(&self) -> bool {
        self.shell_effects_allowed
    }

    pub(crate) fn recovery_source(
        &self,
        message: &NativeMessage,
    ) -> Option<IntegrationRecoverySource> {
        if !self.shell_effects_allowed {
            return None;
        }
        let event = self.lifecycle.classify(message)?;
        lotus_windows::diagnostics::record_diagnostic(
            "system_lifecycle.event",
            event.diagnostic_name(),
        );
        match event {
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

    pub(crate) fn diagnostic_snapshot(
        &self,
        graphics: &DeviceState,
        shell: &ShellRuntime,
    ) -> String {
        let lifecycle = match self.lifecycle.health() {
            SystemLifecycleHealth::Healthy => "healthy",
            SystemLifecycleHealth::Degraded => "degraded",
        };
        let input = if shell.input_healthy() {
            "healthy"
        } else {
            "degraded"
        };
        format!(
            "lifecycle={}\ngraphics={:?}\nmonitors={:?}\nmonitor_replicas={}\nmonitor_topology_generation={}\ninput={}",
            lifecycle,
            graphics.health(),
            shell.monitor_integration_health(),
            shell.monitor_replica_count(),
            shell.monitor_topology_generation(),
            input,
        )
    }

    pub(crate) fn recover(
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
        self.lifecycle.recover_registration();
        let mut degraded = false;
        if let Err(error) = context
            .primary_dock
            .window()
            .refresh_placement(context.shell.preferences())
        {
            degraded = true;
            lotus_windows::diagnostics::record_error(
                "integration.primary_placement_failed",
                &error,
            );
        }
        if let Some(areas) = self.work_areas.as_mut() {
            areas.sync(context.shell.preferences(), context.primary_dock.window());
        }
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
        if let Err(error) = context.shell.refresh_placement(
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
        if let Err(error) = context.shell.sync_monitor_docks(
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
            context.dock_model,
            context.window_tracker,
            context.shell,
        ) {
            degraded = true;
            lotus_windows::diagnostics::record_error(
                "integration.presentation_recovery_failed",
                &error,
            );
        }

        context.primary_dock.invalidate();
        context.shell.invalidate_surfaces();
        self.record_recovery_outcome(source, context, degraded)
    }

    fn record_recovery_outcome(
        &self,
        source: IntegrationRecoverySource,
        context: &IntegrationRecoveryContext<'_>,
        mut degraded: bool,
    ) -> IntegrationRecoveryOutcome {
        let lifecycle_health = match self.lifecycle.health() {
            SystemLifecycleHealth::Healthy => "healthy",
            SystemLifecycleHealth::Degraded => {
                degraded = true;
                "degraded"
            }
        };
        let input_health = if context.shell.input_healthy() {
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
                "source={} lifecycle={} graphics={:?} monitors={:?} replicas={} topology={} input={}",
                source.diagnostic_name(),
                lifecycle_health,
                context.graphics.health(),
                context.shell.monitor_integration_health(),
                context.shell.monitor_replica_count(),
                context.shell.monitor_topology_generation(),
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
