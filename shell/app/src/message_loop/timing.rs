use lotus_windows::diagnostics::responsiveness::{METRICS, SlowUiEvent, UiMessagePhase};
use lotus_windows::window::interaction::{NativeMessage, monotonic_millis};

use super::MessageLoop;
use crate::presentation::PresentationSurface;

#[derive(Default)]
pub(super) struct MessageTiming {
    phase_us: [u64; UiMessagePhase::ALL.len()],
    accounted_us: u64,
    pub(super) graphics_recovered: bool,
}

impl MessageTiming {
    pub(super) fn record(&mut self, phase: UiMessagePhase, duration: std::time::Duration) {
        let micros = METRICS.record_ui_phase(phase, duration);
        self.phase_us[phase.index()] = self.phase_us[phase.index()].saturating_add(micros);
        self.accounted_us = self.accounted_us.saturating_add(micros);
    }

    pub(super) fn measure<T>(
        &mut self,
        phase: UiMessagePhase,
        work: impl FnOnce() -> T,
    ) -> T {
        let started = std::time::Instant::now();
        let result = work();
        self.record(phase, started.elapsed());
        result
    }

    fn slowest(&self) -> (UiMessagePhase, u64) {
        UiMessagePhase::ALL
            .into_iter()
            .map(|phase| (phase, self.phase_us[phase.index()]))
            .max_by_key(|(_, micros)| *micros)
            .unwrap_or((UiMessagePhase::Dispatch, 0))
    }
}

impl MessageLoop<'_, '_> {
    pub(super) fn record_message_timing(
        &self,
        message: &NativeMessage,
        total: std::time::Duration,
        timing: &MessageTiming,
    ) {
        let Some(total_us) = METRICS.record_ui_message(total) else {
            return;
        };
        let (phase, phase_us) = timing.slowest();
        let (aux_dirty, aux_animating, visible_features) =
            self.shell.diagnostic_surface_masks();
        let dirty_surface_mask = aux_dirty
            | (u32::from(self.primary_dock.is_dirty()) * PresentationSurface::Dock.bit());
        let animating_surface_mask = aux_animating
            | (u32::from(self.primary_dock.is_animating())
                * PresentationSurface::Dock.bit());
        METRICS.record_slow_ui_event(SlowUiEvent {
            timestamp_ms: monotonic_millis(),
            message_id: message.id(),
            category: if message.is_thread_message() {
                "thread"
            } else {
                "window"
            },
            total_us,
            accounted_us: timing.accounted_us,
            slowest_phase: phase,
            slowest_phase_us: phase_us,
            window_count: self.window_tracker.current_windows().len(),
            monitor_replica_count: self.shell.monitor_replica_count(),
            dirty_surface_mask,
            animating_surface_mask,
            graphics_generation: self.graphics.generation(),
            graphics_recovered: timing.graphics_recovered,
            visible_feature_mask: visible_features
                | (u32::from(self.primary_dock.window().is_visible())
                    * PresentationSurface::Dock.bit()),
            input_fail_open: !self.shell.input_healthy(),
        });
    }
}
