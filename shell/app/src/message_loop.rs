use lotus_ui::frame::FrameTrigger;
use lotus_windows::applications::activation::activation_requests_pending;
use lotus_windows::applications::window_tracker::{MaximizedDisplays, WindowTracker};
use lotus_windows::diagnostics::responsiveness::{METRICS, UiMessagePhase};
use lotus_windows::graphics::recovery::GraphicsRecoveryScheduler;
use lotus_windows::graphics::{DeviceState, GraphicsDeviceHealth};
use lotus_windows::system::heartbeat::{HeartbeatCadence, UiHeartbeatTimer};
use lotus_windows::window::interaction::{
    NativeMessage, WorkerWake, next_message, request_exit, take_priority_message,
};

use crate::ShellRuntime;
use crate::desktop::recovery::IntegrationRecoveryContext;
use crate::error::AppError;
use crate::features::dock::DockRuntime;
use crate::features::dock::primary::PrimaryDock;
use crate::presentation::frame::flush_frame;
use crate::presentation::layout;
use crate::settings::events as settings_events;

mod events;
mod graphics_recovery;
mod timing;
mod wakes;
mod windows;

use timing::MessageTiming;

pub(crate) struct RuntimeServices<'a> {
    pub(crate) open_onboarding: bool,
    pub(crate) post_install_health: Option<lotus_windows::update::PostInstallHealthCheck>,
    pub(crate) integration: &'a mut crate::desktop::recovery::IntegrationRecovery,
}

impl RuntimeServices<'_> {
    fn requires_maintenance(tracker: &WindowTracker) -> bool {
        activation_requests_pending() || !tracker.is_running()
    }
}

pub(crate) fn run_message_loop(
    runtime: &mut RuntimeServices<'_>,
    primary_dock: &mut PrimaryDock,
    graphics: &mut DeviceState,
    window_tracker: &mut WindowTracker,
    dock_model: &mut DockRuntime,
    shell: &mut ShellRuntime,
) -> Result<(), AppError> {
    MessageLoop {
        awaiting_first_frame: shell.session.profile.integrates_shell(),
        heartbeat: UiHeartbeatTimer::default(),
        auto_hide_transition: false,
        maximized: MaximizedDisplays::default(),
        runtime,
        primary_dock,
        graphics,
        window_tracker,
        dock_model,
        shell,
        last_monitor_key: None,
        graphics_recovery: GraphicsRecoveryScheduler::new(),
        continuation_queued: false,
        next_source: 0,
        pending_frame: None,
        auto_hide: lotus_dock::auto_hide::AutoHide::new(std::time::Instant::now()),
        tiling: lotus_windows::applications::tiling::Tiling::start(),
    }
    .run()
}

struct MessageLoop<'a, 'runtime> {
    awaiting_first_frame: bool,
    heartbeat: UiHeartbeatTimer,
    auto_hide_transition: bool,
    maximized: MaximizedDisplays,
    runtime: &'a mut RuntimeServices<'runtime>,
    primary_dock: &'a mut PrimaryDock,
    graphics: &'a mut DeviceState,
    window_tracker: &'a mut WindowTracker,
    dock_model: &'a mut DockRuntime,
    shell: &'a mut ShellRuntime,
    last_monitor_key: Option<layout::MonitorPresentationKey>,
    graphics_recovery: GraphicsRecoveryScheduler,
    continuation_queued: bool,
    next_source: usize,
    pending_frame: Option<FrameTrigger>,
    auto_hide: lotus_dock::auto_hide::AutoHide,
    tiling: Option<lotus_windows::applications::tiling::Tiling>,
}

impl MessageLoop<'_, '_> {
    fn run(&mut self) -> Result<(), AppError> {
        self.refresh_heartbeat()?;
        self.schedule_graphics_recovery()?;
        self.publish_first_frame()?;
        if self.runtime.post_install_health.is_some() {
            self.schedule_event_continuation();
        }
        loop {
            let Some(message) = next_message().map_err(|_error| AppError::MessageLoop)?
            else {
                return Ok(());
            };
            let message = self.prioritize_continuation_boundary(message);

            let started = std::time::Instant::now();
            let mut timing = MessageTiming::default();
            let result = self.process_message(&message, &mut timing);
            // Dispatch and presentation can both enqueue more work, including
            // on a pass interrupted by device loss.
            if self.window_tracker.maintain() || self.events_pending() {
                self.schedule_event_continuation();
            }
            let heartbeat = self.refresh_heartbeat();
            self.record_message_timing(&message, started.elapsed(), &timing);
            heartbeat?;
            if let Err(error) = result
                && !error.defer_for_graphics_recovery(self.graphics)
            {
                return Err(error);
            }
            if self.graphics.health() == GraphicsDeviceHealth::Lost {
                self.schedule_graphics_recovery()?;
            } else {
                // A worker can become ready on a wake with no new paint.
                self.publish_first_frame()?;
                self.complete_post_install_health_if_ready();
            }
        }
    }

    fn refresh_heartbeat(&mut self) -> Result<(), AppError> {
        let cadence = if self.auto_hide_transition {
            HeartbeatCadence::Transition
        } else if self.shell.input_enabled()
            || self.shell.session.profile.integrates_shell()
        {
            HeartbeatCadence::Interactive
        } else if RuntimeServices::requires_maintenance(self.window_tracker) {
            HeartbeatCadence::Maintenance
        } else {
            HeartbeatCadence::Idle
        };
        self.heartbeat.set_cadence(cadence)?;
        Ok(())
    }

    fn prioritize_continuation_boundary(
        &mut self,
        message: NativeMessage,
    ) -> NativeMessage {
        if !message.is_continuation() {
            return message;
        }
        self.continuation_queued = false;
        let Some(priority) = take_priority_message() else {
            return message;
        };

        self.schedule_event_continuation();
        priority
    }

    fn complete_post_install_health_if_ready(&mut self) {
        if self.runtime.post_install_health.is_none()
            || !self.shell.session.confirmed_sign_in_ready()
            || !self.runtime_ready()
        {
            return;
        }
        let Some(health) = self.runtime.post_install_health.take() else {
            return;
        };
        if let Err(error) =
            lotus_windows::update::complete_post_install_runtime_readiness(health)
        {
            lotus_windows::diagnostics::record_error(
                "update.runtime_readiness_writer",
                &error,
            );
        }
    }

    // A frame pass can succeed without presenting when the device was lost.
    // Keep readiness pending through recovery, including on a quiet desktop.
    fn publish_first_frame(&mut self) -> Result<(), AppError> {
        if self.awaiting_first_frame && self.dock_ready() && !self.primary_dock.is_dirty() {
            // The old dock is still selected until the replacement can actually
            // handle input, track windows and own the reserved desktop area.
            if std::env::var_os("LOTUS_VERIFY_SWAP").is_some()
                && (!self.runtime_ready() || !self.runtime.integration.owns_work_area())
            {
                return Ok(());
            }
            lotus_windows::desktop::host::ready(self.primary_dock.window().handle())?;
            self.awaiting_first_frame = false;
            if self.runtime.open_onboarding
                && let Err(error) = self.shell.open_onboarding()
            {
                lotus_windows::diagnostics::record_message(
                    "startup.onboarding",
                    &error.to_string(),
                );
            }
        }
        Ok(())
    }

    fn dock_ready(&self) -> bool {
        self.graphics.health() == GraphicsDeviceHealth::Healthy
            && self.primary_dock.presentation_ready()
    }

    fn runtime_ready(&self) -> bool {
        self.window_tracker.is_running()
            && self.dock_ready()
            && self.shell.runtime_capabilities_ready()
    }

    fn handle_desktop_shortcut(&mut self, message: &NativeMessage) -> bool {
        if self.runtime.integration.owns_work_area()
            && lotus_windows::desktop::host::start_route::is_search(message)
        {
            if let Err(error) = self.shell.toggle_launcher(
                self.primary_dock.window(),
                self.dock_model.items(),
                self.graphics,
            ) {
                lotus_windows::diagnostics::record_error("shell.start_route", &error);
            }
            self.request_frame();
            return true;
        }
        if self.runtime.integration.owns_work_area()
            && let Some(action) = lotus_windows::desktop::desktop_action(message)
        {
            use lotus_windows::desktop::DesktopAction;
            let owner = self.primary_dock.window().handle();
            match action {
                DesktopAction::DockItem(position) => {
                    if let Some(index) = self.dock_model.shortcut_item(position) {
                        self.shell.hide_launcher();
                        self.dock_model.activate_item(index, owner);
                    }
                }
                DesktopAction::ShowDesktop => self.shell.toggle_desktop(),
                DesktopAction::MinimizeAll => self.shell.minimize_all(),
                DesktopAction::UndoMinimizeAll => self.shell.undo_minimize_all(),
                DesktopAction::Files | DesktopAction::Snip => {
                    use crate::desktop::actions::{SystemAction, execute_system_action};
                    let action = if matches!(action, DesktopAction::Snip) {
                        SystemAction::Snip
                    } else {
                        SystemAction::OpenFiles
                    };
                    execute_system_action(action, owner);
                }
            }
            return true;
        }
        false
    }

    fn process_message(
        &mut self,
        message: &NativeMessage,
        timing: &mut MessageTiming,
    ) -> Result<(), AppError> {
        self.refresh_tracked_windows(timing)?;
        if let Some(tiling) = &mut self.tiling {
            if self.runtime.integration.owns_work_area() && self.window_tracker.is_running()
            {
                tiling.handle(
                    message,
                    self.window_tracker,
                    &lotus_windows::applications::tiling::TilingContext {
                        settings: self.shell.preferences(),
                        theme: self.dock_model.scene().theme(),
                        graphics: self.graphics,
                    },
                    self.shell.monitor_topology_generation(),
                    self.heartbeat.matches(message) || self.heartbeat.due(),
                );
            } else {
                tiling.suspend();
            }
        }
        if self.handle_desktop_shortcut(message) {
            return self.finish_pass(false, timing);
        }

        let started = std::time::Instant::now();
        if self.handle_graphics_recovery_wake(message) {
            timing.record(UiMessagePhase::GraphicsRecovery, started.elapsed());
            if self.graphics.health() == GraphicsDeviceHealth::Healthy {
                self.apply_pending_persistence(timing)?;
            }
            return self.finish_pass(false, timing);
        }

        let timer = self.heartbeat.matches(message);
        let heartbeat = timer || self.heartbeat.due();
        if heartbeat {
            self.heartbeat.acknowledge();
            if self.shell.session.supervisor_lost() {
                request_exit(0);
                return Ok(());
            }
            timing.measure(UiMessagePhase::Wake, || self.handle_heartbeat())?;
        }
        if timer {
            self.apply_pending_persistence(timing)?;
            return self.finish_pass(false, timing);
        }

        timing.measure(UiMessagePhase::Dispatch, || message.dispatch());
        if self.shell.input_enabled() && message.is_input_wake() {
            // A due heartbeat already serviced the shortcut mailbox.
            if heartbeat {
                self.apply_pending_persistence(timing)?;
            } else if timing.measure(UiMessagePhase::Wake, || self.handle_input_wake()) {
                self.request_frame();
            }
            return self.finish_pass(false, timing);
        }

        let recovery = self.runtime.integration.recovery_source(message);
        if recovery.is_some() {
            // Drain native geometry before recovery, but never activate a target
            // from the desktop that is about to be replaced.
            self.dock_model.invalidate_interaction();
        }
        let drained = self.drain_events(timing)?;
        self.apply_pending_persistence(timing)?;
        if let Some(source) = recovery {
            self.recover_integration(source, timing);
        }
        self.finish_pass(drained, timing)
    }

    fn handle_heartbeat(&mut self) -> Result<(), AppError> {
        crate::applications::launch::poll(self.shell);
        crate::applications::activation::poll_close_failures(
            self.primary_dock.window().handle(),
        );
        let auto_hide = self.sync_auto_hide()?;
        let maintenance = self.shell.heartbeat_input(
            self.primary_dock.window(),
            self.dock_model.items(),
            self.graphics,
        );
        let input = self.handle_input_wake();
        if maintenance.requests_frame() || auto_hide || input {
            self.request_frame();
        }
        Ok(())
    }

    fn sync_auto_hide(&mut self) -> Result<bool, AppError> {
        use lotus_dock::auto_hide::Reveal;

        let enabled = self.shell.auto_hide_enabled();
        self.maximized.refresh(
            self.window_tracker,
            !enabled
                && self.shell.session.profile.integrates_shell()
                && !self.runtime.integration.owns_work_area(),
        );
        let tick = crate::features::dock::auto_hide::AutoHideTick::new(
            enabled,
            self.shell.context_menu_is_visible(),
            &self.maximized,
        );
        let previous = self.auto_hide.frame();
        let frame = tick.update(
            &mut self.auto_hide,
            self.primary_dock.window().surface(),
            self.maximized.primary(),
            self.dock_model.scene().drag().is_some() || self.shell.launcher_is_visible(),
            |pointer| self.shell.status_contains_pointer(pointer),
        )?;
        if let Some(frame) = frame {
            self.shell.apply_status_reveal(frame)?;
            if frame == Reveal::Hidden {
                self.primary_dock.stop_animation();
            } else if previous == Reveal::Hidden {
                self.primary_dock.invalidate();
            }
        }
        let monitors_changed = self.shell.sync_monitor_auto_hide(&tick)?;
        // Present terminal frames and deferred monitor changes on this pass.
        // Only a slide still in progress needs another transition heartbeat.
        self.auto_hide_transition = tick.any_sliding();
        Ok(frame.is_some() || monitors_changed)
    }

    fn refresh_tracked_windows(
        &mut self,
        timing: &mut MessageTiming,
    ) -> Result<(), AppError> {
        let tracker = timing.measure(UiMessagePhase::Tracker, || {
            windows::drain_tracker_snapshot(&mut windows::TrackerEventContext {
                primary_dock: self.primary_dock,
                graphics: self.graphics,
                window_tracker: self.window_tracker,
                dock_model: self.dock_model,
                shell: self.shell,
            })
        })?;

        if tracker.monitor_sync {
            self.last_monitor_key = None;
        }
        if tracker.frame {
            self.request_frame();
        }

        Ok(())
    }

    fn request_frame(&mut self) {
        // A change must not downgrade a queued animation tick.
        self.pending_frame.get_or_insert(FrameTrigger::Changes);
    }

    fn finish_pass(
        &mut self,
        drained: bool,
        timing: &mut MessageTiming,
    ) -> Result<(), AppError> {
        for wake in WorkerWake::pending() {
            let phase = if matches!(wake, WorkerWake::Icons) {
                UiMessagePhase::Asset
            } else {
                UiMessagePhase::Wake
            };
            timing.measure(phase, || self.process_wake(wake))?;
        }
        if self.shell.sync_task_activity(self.dock_model) {
            self.primary_dock.invalidate();
            self.request_frame();
        }
        if self.graphics.health() == GraphicsDeviceHealth::Lost {
            METRICS.record_ui_work(drained, false, false);
            return Ok(());
        }
        let synced = self.sync_monitor_presentation(timing)?;
        let frame = self.pending_frame;
        if let Some(trigger) = frame {
            let complete = timing.measure(UiMessagePhase::Frame, || {
                flush_frame(
                    self.primary_dock,
                    self.graphics,
                    self.dock_model,
                    self.shell,
                    trigger,
                )
            })?;

            if self.graphics.health() == GraphicsDeviceHealth::Healthy {
                self.pending_frame = None;
                if complete && self.graphics_recovery.finish_recovery() {
                    timing.graphics_recovered = true;
                    lotus_windows::diagnostics::record_diagnostic(
                        "graphics.recovered",
                        &format!("generation={}", self.graphics.generation()),
                    );
                }
            }
        }
        METRICS.record_ui_work(drained, synced, frame.is_some());
        Ok(())
    }

    fn sync_monitor_presentation(
        &mut self,
        timing: &mut MessageTiming,
    ) -> Result<bool, AppError> {
        let key = layout::monitor_presentation_key(
            self.window_tracker,
            self.dock_model,
            self.shell,
        );
        if self.last_monitor_key == Some(key) {
            return Ok(false);
        }
        timing.measure(UiMessagePhase::MonitorSync, || {
            layout::sync_monitor_presentation(
                self.primary_dock,
                self.graphics,
                self.window_tracker,
                self.dock_model,
                self.shell,
            )
        })?;
        let topology = self.shell.monitor_topology_generation();
        self.shell
            .context_menu
            .placements
            .sync(self.window_tracker, topology);
        self.last_monitor_key = Some(key);

        Ok(true)
    }

    fn settings_context(&mut self) -> settings_events::SettingsEventContext<'_> {
        settings_events::SettingsEventContext {
            primary_dock: self.primary_dock,
            graphics: self.graphics,
            window_tracker: self.window_tracker,
            dock_model: self.dock_model,
            shell: self.shell,
            integration: self.runtime.integration,
        }
    }

    fn apply_pending_persistence(
        &mut self,
        timing: &mut MessageTiming,
    ) -> Result<(), AppError> {
        let reservation = |settings: &lotus_core::settings::DockSettings| {
            (
                settings.auto_hide_dock,
                settings.show_on_all_monitors,
                settings.dock_height(),
                settings.bottom_offset,
            )
        };
        let previous_reservation = reservation(self.shell.preferences());
        let changed = timing.measure(UiMessagePhase::Persistence, || {
            settings_events::apply_persistence_completion(&mut self.settings_context())
        });
        if changed {
            if previous_reservation != reservation(self.shell.preferences()) {
                self.recover_integration(
                    crate::desktop::recovery::IntegrationRecoverySource::Settings,
                    timing,
                );
            }
            self.request_frame();
            self.sync_auto_hide()?;
        }
        Ok(())
    }

    fn recover_integration(
        &mut self,
        source: crate::desktop::recovery::IntegrationRecoverySource,
        timing: &mut MessageTiming,
    ) {
        let started = std::time::Instant::now();
        if matches!(
            source,
            crate::desktop::recovery::IntegrationRecoverySource::Settings
        ) && self.graphics.health() == GraphicsDeviceHealth::Lost
        {
            self.graphics_recovery.reset();
        }
        self.runtime.integration.recover(
            source,
            &mut IntegrationRecoveryContext {
                primary_dock: self.primary_dock,
                graphics: self.graphics,
                window_tracker: self.window_tracker,
                dock_model: self.dock_model,
                shell: self.shell,
            },
        );
        timing.record(UiMessagePhase::Integration, started.elapsed());
        self.last_monitor_key = None;
        self.request_frame();
    }
}
