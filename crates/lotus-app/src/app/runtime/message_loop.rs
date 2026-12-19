use lotus_ui::frame::FrameTrigger;
use lotus_windows::graphics::{DeviceState, GraphicsDeviceHealth, SurfaceError};
use lotus_windows::heartbeat::{HeartbeatCadence, UiHeartbeatTimer};
use lotus_windows::interaction::{NativeMessage, next_message, take_priority_message};
use lotus_windows::responsiveness::{METRICS, UiMessagePhase};
use lotus_windows::window_tracker::WindowTracker;

use super::work::RuntimeWork;
use super::{dock_events, presentation, settings_events, window_events};
use crate::app::integration::IntegrationRecoveryContext;
use crate::app::modules::ModuleHost;
use crate::app::primary_dock::PrimaryDock;
use crate::app::{AppError, DockRuntime, RuntimeServices};

mod frame;
mod graphics_recovery;
mod timing;
mod wakes;

use graphics_recovery::GraphicsRecoveryScheduler;
use timing::MessageTiming;
use wakes::{WakeEvents, is_input_wake};

impl RuntimeServices<'_> {
    fn requires_maintenance(tracker: &WindowTracker) -> bool {
        lotus_windows::activation::activation_requests_pending() || !tracker.is_running()
    }
}

pub(crate) fn run_message_loop(
    runtime: &mut RuntimeServices<'_>,
    primary_dock: &mut PrimaryDock,
    graphics: &mut DeviceState,
    window_tracker: &mut WindowTracker,
    dock_model: &mut DockRuntime,
    auxiliary: &mut ModuleHost,
) -> Result<(), AppError> {
    MessageLoop {
        awaiting_first_frame: runtime.session.integrates_shell(),
        supervisor: runtime
            .session
            .integrates_shell()
            .then(lotus_windows::desktop::host::Supervisor::inherited)
            .flatten(),
        heartbeat: UiHeartbeatTimer::default(),
        auto_hide_transition: false,
        maximized: lotus_windows::window_tracker::MaximizedDisplays::default(),
        runtime,
        primary_dock,
        graphics,
        window_tracker,
        dock_model,
        auxiliary,
        last_monitor_key: None,
        graphics_recovery: GraphicsRecoveryScheduler::new(),
        continuation_queued: false,
        pending_monitor_sync: false,
        pending_frame: false,
        auto_hide: lotus_dock::auto_hide::AutoHide::new(std::time::Instant::now()),
    }
    .run()
}

pub(crate) fn flush_frame(
    primary_dock: &mut PrimaryDock,
    graphics: &mut DeviceState,
    dock_model: &mut DockRuntime,
    auxiliary: &mut ModuleHost,
    trigger: FrameTrigger,
) -> Result<(), AppError> {
    frame::flush_frame(primary_dock, graphics, dock_model, auxiliary, trigger)
}

struct MessageLoop<'a, 'runtime> {
    awaiting_first_frame: bool,
    supervisor: Option<lotus_windows::desktop::host::Supervisor>,
    heartbeat: UiHeartbeatTimer,
    auto_hide_transition: bool,
    maximized: lotus_windows::window_tracker::MaximizedDisplays,
    runtime: &'a mut RuntimeServices<'runtime>,
    primary_dock: &'a mut PrimaryDock,
    graphics: &'a mut DeviceState,
    window_tracker: &'a mut WindowTracker,
    dock_model: &'a mut DockRuntime,
    auxiliary: &'a mut ModuleHost,
    last_monitor_key: Option<presentation::MonitorPresentationKey>,
    graphics_recovery: GraphicsRecoveryScheduler,
    continuation_queued: bool,
    pending_monitor_sync: bool,
    pending_frame: bool,
    auto_hide: lotus_dock::auto_hide::AutoHide,
}

impl MessageLoop<'_, '_> {
    fn run(&mut self) -> Result<(), AppError> {
        self.refresh_heartbeat()?;
        self.schedule_graphics_recovery();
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
            let graphics_generation = self.graphics.generation();
            let mut timing = MessageTiming::default();
            let result = self.process_message(&message, &mut timing);
            if result.is_ok() {
                if self.window_tracker.maintain() {
                    self.schedule_event_continuation();
                }

                self.refresh_heartbeat()?;
            }
            let total = started.elapsed();
            METRICS.record_ui_message(total);
            self.record_slow_message(&message, total, timing, graphics_generation);
            match result {
                Ok(()) => self.complete_post_install_health_if_ready(),
                Err(AppError::Surface(SurfaceError::DeviceLost(loss))) => {
                    self.graphics.mark_lost(loss);
                    self.auxiliary.mark_presentations_unavailable();
                    self.primary_dock.window().set_animation_active(false)?;
                    self.schedule_graphics_recovery();
                }
                Err(AppError::GraphicsUnavailable)
                    if self.graphics.health() == GraphicsDeviceHealth::Lost =>
                {
                    self.auxiliary.mark_presentations_unavailable();
                    self.primary_dock.window().set_animation_active(false)?;
                    self.schedule_graphics_recovery();
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn refresh_heartbeat(&mut self) -> Result<(), AppError> {
        let cadence = if self.auto_hide_transition {
            HeartbeatCadence::Transition
        } else if self.auxiliary.input_enabled()
            || self.runtime.session.auto_hide(self.dock_model.settings())
            || self.runtime.session.integrates_shell()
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
        if !message.is_thread_message()
            || !lotus_windows::interaction::is_runtime_continuation(message.id())
        {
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
            || !self.supervisor.as_ref().is_some_and(
                lotus_windows::desktop::host::Supervisor::confirmed_sign_in_ready,
            )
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
            lotus_windows::desktop::host::ready(self.primary_dock.window().handle())?;
            self.awaiting_first_frame = false;
            if self.runtime.open_onboarding {
                match self.auxiliary.open_onboarding(self.dock_model.settings()) {
                    Ok(()) => crate::app::startup::finish_first_run(),
                    Err(error) => lotus_windows::diagnostics::record_message(
                        "startup.onboarding",
                        &error.to_string(),
                    ),
                }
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
            && self.auxiliary.runtime_capabilities_ready()
    }

    fn handle_desktop_shortcut(&mut self, message: &NativeMessage) -> bool {
        if self.runtime.integration.owns_work_area()
            && let Some(action) = lotus_windows::desktop::desktop_action(message)
        {
            use lotus_windows::desktop::DesktopAction;
            let owner = self.primary_dock.window().handle();
            match action {
                DesktopAction::DockItem(position) => {
                    let scene = self.dock_model.scene();
                    let size = scene.desired_size();
                    if let Some(item) = scene
                        .layout(size.width(), size.height())
                        .items
                        .into_iter()
                        .filter(|item| !item.exiting)
                        .nth(position)
                    {
                        self.auxiliary.hide_launcher();
                        self.dock_model.activate(
                            crate::app::visuals::DockHitTarget::Item(item.source_index),
                            owner,
                        );
                    }
                }
                DesktopAction::ShowDesktop => self.auxiliary.toggle_desktop(),
                DesktopAction::Files | DesktopAction::Snip => {
                    use crate::app::system_actions::{SystemAction, execute_system_action};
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
        if message.is_thread_message()
            && lotus_windows::interaction::is_runtime_continuation(message.id())
        {
            self.continuation_queued = false;
        }
        self.refresh_tracked_windows(timing)?;
        if self.handle_desktop_shortcut(message) {
            return Ok(());
        }

        let recovery_started = std::time::Instant::now();
        if self.handle_graphics_recovery_wake(message)? {
            timing.record(UiMessagePhase::GraphicsRecovery, recovery_started.elapsed());
            if self.graphics.health() == GraphicsDeviceHealth::Healthy {
                self.flush_pending_work(false, timing)?;
            }
            return Ok(());
        }
        if message.is_thread_message()
            && self.heartbeat.matches(message.id(), message.parameter())
        {
            self.heartbeat.acknowledge();
            return self.handle_heartbeat(timing);
        }
        if self.heartbeat.due() {
            self.heartbeat.acknowledge();
            self.handle_heartbeat(timing)?;
        }
        if self.auxiliary.input_enabled() && is_input_wake(message.id()) {
            let started = std::time::Instant::now();
            message.dispatch();
            timing.record(UiMessagePhase::Dispatch, started.elapsed());
            let started = std::time::Instant::now();
            let input_frame = self.handle_input_wake();
            timing.record(UiMessagePhase::Wake, started.elapsed());
            self.flush_pending_work(input_frame, timing)?;
            return Ok(());
        }
        let mut work =
            message
                .target_window()
                .map_or_else(RuntimeWork::default, |window| {
                    if self.auxiliary.switcher_owns_window(window) {
                        RuntimeWork::SWITCHER_EVENTS
                    } else if self.auxiliary.monitor_docks_own_window(window) {
                        RuntimeWork::MONITOR_EVENTS
                    } else {
                        RuntimeWork::WINDOW_EVENTS
                    }
                });

        if self.pending_monitor_sync {
            work.insert(RuntimeWork::MONITOR_SYNC);
        }
        if self.pending_frame {
            work.insert(RuntimeWork::FRAME);
        }

        let wakes = WakeEvents::from_message(message.id());
        if wakes.any() {
            work.insert(RuntimeWork::WAKES);
        }
        let started = std::time::Instant::now();
        message.dispatch();
        timing.record(UiMessagePhase::Dispatch, started.elapsed());
        let integration_recovery = self
            .runtime
            .integration
            .recovery_source(message, self.primary_dock.window());
        self.include_pending_event_work(&mut work);
        let drained = self.drain_events_with_budget(work, timing)?;
        if drained.changed {
            work.insert(RuntimeWork::FRAME);
        }
        if drained.animation_tick {
            work.insert(RuntimeWork::ANIMATION_TICK);
            work.insert(RuntimeWork::FRAME);
        }
        if self.apply_pending_persistence(timing)? {
            work.insert(RuntimeWork::FRAME);
        }
        if work.contains(RuntimeWork::WAKES) && self.process_wakes(wakes, timing)? {
            work.insert(RuntimeWork::FRAME);
        }
        if let Some(source) = integration_recovery {
            self.recover_integration(source, &mut work, timing);
        }
        if self.auxiliary.sync_task_activity(self.dock_model) {
            self.primary_dock.invalidate();
            work.insert(RuntimeWork::FRAME);
        }
        let monitor_sync = self.sync_monitor_presentation(work, timing)?;
        if work.contains(RuntimeWork::MONITOR_SYNC)
            && self.graphics.health() == GraphicsDeviceHealth::Healthy
        {
            self.pending_monitor_sync = false;
        }
        if work.contains(RuntimeWork::FRAME) {
            let started = std::time::Instant::now();
            self.flush_frame(if work.contains(RuntimeWork::ANIMATION_TICK) {
                FrameTrigger::AnimationTick
            } else {
                FrameTrigger::Changes
            })?;
            timing.record(UiMessagePhase::Frame, started.elapsed());
            if self.graphics.health() == GraphicsDeviceHealth::Healthy {
                self.pending_frame = false;
            }
        }
        METRICS.record_ui_work(
            work.needs_event_drain(),
            monitor_sync,
            work.contains(RuntimeWork::FRAME),
        );
        Ok(())
    }

    fn handle_heartbeat(&mut self, timing: &mut MessageTiming) -> Result<(), AppError> {
        if self
            .supervisor
            .as_mut()
            .is_some_and(lotus_windows::desktop::host::Supervisor::lost)
        {
            lotus_windows::interaction::request_exit(0);
            return Ok(());
        }
        crate::app::shell_launch::poll(self.auxiliary);
        crate::app::activation::poll_close_failures(self.primary_dock.window().handle());
        let auto_hide_changed = self.sync_auto_hide()?;
        let input_maintenance = self.auxiliary.heartbeat_input(
            self.primary_dock.window(),
            self.dock_model,
            self.graphics,
        );
        let started = std::time::Instant::now();
        let input_changed = self.handle_input_wake();
        // A due heartbeat can run before the current native message is dispatched.
        let persistence_changed = self.apply_pending_persistence(timing)?;
        let frame = input_maintenance.requests_frame()
            || auto_hide_changed
            || input_changed
            || persistence_changed;
        timing.record(UiMessagePhase::Wake, started.elapsed());
        self.flush_pending_work(frame, timing)?;
        Ok(())
    }

    fn sync_auto_hide(&mut self) -> Result<bool, AppError> {
        use lotus_dock::auto_hide::Reveal;

        let enabled = self.runtime.session.auto_hide(self.dock_model.settings());
        self.maximized.refresh(
            self.window_tracker,
            !enabled
                && self.runtime.session.integrates_shell()
                && !self.runtime.integration.owns_work_area(),
        );
        let tick = crate::app::auto_hide::AutoHideTick::new(
            enabled,
            self.auxiliary.context_menu_is_visible(),
            &self.maximized,
        );
        let previous = self.auto_hide.frame();
        let frame = tick.update(
            &mut self.auto_hide,
            self.primary_dock.window().surface(),
            self.maximized.primary(),
            self.dock_model.scene().drag().is_some()
                || self.auxiliary.launcher_is_visible(),
            |pointer| self.auxiliary.status_contains_pointer(pointer),
        )?;
        if let Some(frame) = frame {
            self.auxiliary.apply_status_reveal(frame)?;
            if frame == Reveal::Hidden {
                self.primary_dock.stop_animation();
            } else if previous == Reveal::Hidden {
                self.primary_dock.invalidate();
            }
        }
        let monitors_changed = self.auxiliary.sync_monitor_auto_hide(&tick)?;
        self.auto_hide_transition = frame.is_some() || monitors_changed;
        Ok(self.auto_hide_transition)
    }

    fn refresh_tracked_windows(
        &mut self,
        timing: &mut MessageTiming,
    ) -> Result<(), AppError> {
        let started = std::time::Instant::now();
        let tracker = window_events::drain_tracker_snapshot(
            &mut window_events::TrackerEventContext {
                primary_dock: self.primary_dock,
                graphics: self.graphics,
                window_tracker: self.window_tracker,
                dock_model: self.dock_model,
                auxiliary: self.auxiliary,
            },
        )?;

        self.pending_monitor_sync |= tracker.monitor_sync;
        self.pending_frame |= tracker.frame;
        timing.record(UiMessagePhase::Tracker, started.elapsed());
        Ok(())
    }

    fn flush_pending_work(
        &mut self,
        additional_frame: bool,
        timing: &mut MessageTiming,
    ) -> Result<(), AppError> {
        let work = if self.pending_monitor_sync {
            RuntimeWork::MONITOR_SYNC
        } else {
            RuntimeWork::default()
        };
        if self.auxiliary.sync_task_activity(self.dock_model) {
            self.primary_dock.invalidate();
            self.pending_frame = true;
        }
        let monitor_sync = self.sync_monitor_presentation(work, timing)?;
        if self.graphics.health() == GraphicsDeviceHealth::Healthy {
            self.pending_monitor_sync = false;
        }

        let frame = additional_frame || self.pending_frame;
        if frame {
            let started = std::time::Instant::now();
            self.flush_frame(FrameTrigger::Changes)?;
            timing.record(UiMessagePhase::Frame, started.elapsed());
            if self.graphics.health() == GraphicsDeviceHealth::Healthy {
                self.pending_frame = false;
            }
        }
        METRICS.record_ui_work(false, monitor_sync, frame);
        Ok(())
    }

    fn include_pending_event_work(&self, work: &mut RuntimeWork) {
        if self.primary_dock.window().has_pending_events()
            || self.auxiliary.has_pending_window_events()
        {
            work.insert(RuntimeWork::WINDOW_EVENTS);
        }
        if self.auxiliary.has_pending_settings_events() {
            work.insert(RuntimeWork::SETTINGS_EVENTS);
        }
        if self.auxiliary.has_pending_switcher_events() {
            work.insert(RuntimeWork::SWITCHER_EVENTS);
        }
        if self.auxiliary.has_pending_monitor_events() {
            work.insert(RuntimeWork::MONITOR_EVENTS);
        }
    }

    fn drain_events_with_budget(
        &mut self,
        work: RuntimeWork,
        timing: &mut MessageTiming,
    ) -> Result<EventDrainOutcome, AppError> {
        const MAX_DRAIN_ROUNDS: usize = 4;

        let mut budget = EventDrainBudget::new();
        let mut rounds = 1;
        let mut outcome = self.drain_events(work, timing, &mut budget)?;
        loop {
            let mut pending = RuntimeWork::default();
            self.include_pending_event_work(&mut pending);
            if !pending.needs_event_drain() {
                return Ok(outcome);
            }
            if rounds >= MAX_DRAIN_ROUNDS || budget.exhausted() {
                self.schedule_event_continuation();
                return Ok(outcome);
            }
            let additional = self.drain_events(pending, timing, &mut budget)?;
            outcome.animation_tick |= additional.animation_tick;
            outcome.changed |= additional.changed;
            rounds += 1;
        }
    }

    fn schedule_event_continuation(&mut self) {
        if self.continuation_queued {
            return;
        }
        self.continuation_queued = lotus_windows::interaction::post_runtime_continuation();
        if !self.continuation_queued {
            lotus_windows::diagnostics::record_message(
                "runtime.continuation_wake_failed",
                "pending UI work will resume on the next native message",
            );
        }
    }

    fn drain_events(
        &mut self,
        work: RuntimeWork,
        timing: &mut MessageTiming,
        budget: &mut EventDrainBudget,
    ) -> Result<EventDrainOutcome, AppError> {
        let mut animation_tick = false;
        let mut changed = false;
        if work.contains(RuntimeWork::WINDOW_EVENTS) {
            let started = std::time::Instant::now();
            let allowance = budget.allowance(32);
            let outcome = window_events::drain_window_events(
                self.primary_dock,
                self.graphics,
                self.dock_model,
                self.auxiliary,
                &self.runtime.settings_persistence,
                allowance,
            )?;
            budget.consume(outcome.drained_events);
            animation_tick = outcome.animation_tick;
            changed |= outcome.drained_events != 0;
            timing.record(UiMessagePhase::WindowDrain, started.elapsed());
        }
        if work.contains(RuntimeWork::SETTINGS_EVENTS) && !budget.exhausted() {
            let started = std::time::Instant::now();
            let drained = settings_events::drain_settings_events_up_to(
                &mut self.settings_context(),
                budget.allowance(8),
            );
            budget.consume(drained);
            changed |= drained != 0;
            timing.record(UiMessagePhase::SettingsDrain, started.elapsed());
        }
        if work.contains(RuntimeWork::SWITCHER_EVENTS) && !budget.exhausted() {
            let started = std::time::Instant::now();
            let drained = self
                .auxiliary
                .drain_switcher_events_up_to(self.graphics, budget.allowance(8));
            budget.consume(drained);
            changed |= drained != 0;
            timing.record(UiMessagePhase::SwitcherDrain, started.elapsed());
        }
        if work.contains(RuntimeWork::MONITOR_EVENTS) && !budget.exhausted() {
            let started = std::time::Instant::now();
            let outcome = self
                .auxiliary
                .drain_monitor_dock_events_up_to(self.graphics, budget.allowance(8))?;
            budget.consume(outcome.drained_events);
            changed |= outcome.drained_events != 0;
            for action in outcome.actions {
                dock_events::execute_dock_action(
                    action,
                    self.primary_dock,
                    self.graphics,
                    self.dock_model,
                    self.auxiliary,
                    &self.runtime.settings_persistence,
                )?;
            }
            timing.record(UiMessagePhase::MonitorDrain, started.elapsed());
        }

        Ok(EventDrainOutcome {
            animation_tick,
            changed,
        })
    }

    fn sync_monitor_presentation(
        &mut self,
        work: RuntimeWork,
        timing: &mut MessageTiming,
    ) -> Result<bool, AppError> {
        let key = presentation::monitor_presentation_key(
            self.window_tracker,
            self.dock_model,
            self.auxiliary,
        );
        if !work.contains(RuntimeWork::MONITOR_SYNC) && self.last_monitor_key == Some(key) {
            return Ok(false);
        }
        let started = std::time::Instant::now();
        presentation::sync_monitor_presentation(
            self.runtime.session,
            self.primary_dock,
            self.graphics,
            self.window_tracker,
            self.dock_model,
            self.auxiliary,
        )?;
        self.last_monitor_key = Some(key);
        timing.record(UiMessagePhase::MonitorSync, started.elapsed());
        Ok(true)
    }

    fn settings_context(&mut self) -> settings_events::SettingsEventContext<'_> {
        settings_events::SettingsEventContext {
            primary_dock: self.primary_dock,
            graphics: self.graphics,
            window_tracker: self.window_tracker,
            dock_model: self.dock_model,
            auxiliary: self.auxiliary,
            integration: self.runtime.integration,
            settings_persistence: &self.runtime.settings_persistence,
            startup_mode: self.runtime.startup_mode,
        }
    }

    fn apply_pending_persistence(
        &mut self,
        timing: &mut MessageTiming,
    ) -> Result<bool, AppError> {
        let reservation = |settings: &lotus_core::settings::DockSettings| {
            (
                settings.auto_hide_dock,
                settings.show_on_all_monitors,
                settings.dock_height(),
                settings.bottom_offset,
            )
        };
        let previous_reservation = reservation(self.dock_model.settings());
        let started = std::time::Instant::now();

        let changed =
            settings_events::apply_persistence_completion(&mut self.settings_context())?;
        timing.record(UiMessagePhase::Persistence, started.elapsed());
        if changed {
            if previous_reservation != reservation(self.dock_model.settings()) {
                let mut work = RuntimeWork::default();
                self.recover_integration(
                    crate::app::integration::IntegrationRecoverySource::Settings,
                    &mut work,
                    timing,
                );
            }
            self.sync_auto_hide()?;
        }
        Ok(changed)
    }

    fn flush_frame(&mut self, trigger: FrameTrigger) -> Result<(), AppError> {
        flush_frame(
            self.primary_dock,
            self.graphics,
            self.dock_model,
            self.auxiliary,
            trigger,
        )?;
        self.schedule_graphics_recovery();
        self.publish_first_frame()
    }

    fn recover_integration(
        &mut self,
        source: crate::app::integration::IntegrationRecoverySource,
        work: &mut RuntimeWork,
        timing: &mut MessageTiming,
    ) {
        let started = std::time::Instant::now();
        if matches!(
            source,
            crate::app::integration::IntegrationRecoverySource::Settings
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
                auxiliary: self.auxiliary,
            },
        );
        timing.record(UiMessagePhase::Integration, started.elapsed());
        self.last_monitor_key = None;
        work.insert(RuntimeWork::FRAME);
    }
}

#[derive(Clone, Copy, Default)]
struct EventDrainOutcome {
    animation_tick: bool,
    changed: bool,
}

struct EventDrainBudget {
    started: std::time::Instant,
    remaining: usize,
}

impl EventDrainBudget {
    const MAX_EVENTS: usize = 64;
    const MAX_TIME: std::time::Duration = std::time::Duration::from_millis(2);

    fn new() -> Self {
        Self {
            started: std::time::Instant::now(),
            remaining: Self::MAX_EVENTS,
        }
    }

    fn allowance(&self, quantum: usize) -> usize {
        if self.exhausted() {
            0
        } else {
            self.remaining.min(quantum)
        }
    }

    fn consume(&mut self, processed: usize) {
        self.remaining = self.remaining.saturating_sub(processed);
    }

    fn exhausted(&self) -> bool {
        self.remaining == 0 || self.started.elapsed() >= Self::MAX_TIME
    }
}
