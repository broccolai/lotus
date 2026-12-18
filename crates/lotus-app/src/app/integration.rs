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
    Settings,
    DisplayChange,
    SystemResume,
    SessionUnlock,
}

pub(super) enum IntegrationRecoveryOutcome {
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

pub(super) struct IntegrationRecovery {
    work_areas: Option<lotus_windows::desktop::WorkAreas>,
    lifecycle: SystemLifecycleObserver,
    shell_effects_allowed: bool,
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
            lifecycle: SystemLifecycleObserver::register(dock.handle()),
            shell_effects_allowed: session.integrates_shell(),
        }
    }

    pub(super) const fn owns_work_area(&self) -> bool {
        self.work_areas.is_some()
    }

    pub(super) const fn shell_effects_allowed(&self) -> bool {
        self.shell_effects_allowed
    }

    pub(super) fn recovery_source(
        &self,
        message: &NativeMessage,
        dock: &DockWindow,
    ) -> Option<IntegrationRecoverySource> {
        if !self.shell_effects_allowed {
            return None;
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
        format!(
            "lifecycle={}\ngraphics={:?}\nmonitors={:?}\nmonitor_replicas={}\nmonitor_topology_generation={}\ninput={}",
            lifecycle,
            graphics.health(),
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
                "source={} lifecycle={} graphics={:?} monitors={:?} replicas={} topology={} input={}",
                source.diagnostic_name(),
                lifecycle_health,
                context.graphics.health(),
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
