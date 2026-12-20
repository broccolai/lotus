use lotus_ui::frame::FrameTrigger;
use lotus_windows::diagnostics::responsiveness::UiMessagePhase;
use lotus_windows::window::interaction::post_runtime_continuation;

use super::{MessageLoop, MessageTiming, windows};
use crate::error::AppError;
use crate::features::dock::events as dock_events;
use crate::presentation::PresentationChange;
use crate::settings::events as settings_events;

#[derive(Clone, Copy)]
enum Source {
    Windows,
    Settings,
    Switcher,
    Monitors,
}

impl Source {
    const ALL: [Self; 4] = [
        Self::Windows,
        Self::Settings,
        Self::Switcher,
        Self::Monitors,
    ];

    fn phase(self) -> UiMessagePhase {
        match self {
            Self::Windows => UiMessagePhase::WindowDrain,
            Self::Settings => UiMessagePhase::SettingsDrain,
            Self::Switcher => UiMessagePhase::SwitcherDrain,
            Self::Monitors => UiMessagePhase::MonitorDrain,
        }
    }

    fn pending(self, ui: &MessageLoop<'_, '_>) -> bool {
        match self {
            Self::Windows => {
                ui.primary_dock.window().has_pending_events()
                    || ui.shell.has_pending_window_events()
            }
            Self::Settings => ui.shell.has_pending_settings_events(),
            Self::Switcher => ui.shell.has_pending_switcher_events(),
            Self::Monitors => ui.shell.has_pending_monitor_events(),
        }
    }
}

impl MessageLoop<'_, '_> {
    pub(super) fn events_pending(&self) -> bool {
        Source::ALL.into_iter().any(|source| source.pending(self))
    }

    pub(super) fn drain_events(
        &mut self,
        timing: &mut MessageTiming,
    ) -> Result<bool, AppError> {
        const MAX_ROUNDS: usize = 4;

        let mut budget = EventDrainBudget::new();
        let mut drained = false;
        for _ in 0..MAX_ROUNDS {
            let mut progress = false;
            for _ in Source::ALL {
                if budget.exhausted() {
                    return Ok(drained);
                }
                // Resume after the last quantum so a busy window cannot starve Settings.
                let source = Source::ALL[self.next_source];
                self.next_source = (self.next_source + 1) % Source::ALL.len();
                if !source.pending(self) {
                    continue;
                }
                let count = timing
                    .measure(source.phase(), || self.drain_source(source, &budget))?;
                budget.consume(count);
                progress |= count != 0;
                drained |= count != 0;
            }
            if !progress || !self.events_pending() {
                self.next_source = 0;
                break;
            }
        }
        Ok(drained)
    }

    fn drain_source(
        &mut self,
        source: Source,
        budget: &EventDrainBudget,
    ) -> Result<usize, AppError> {
        let count = match source {
            Source::Windows => {
                let outcome = windows::drain_window_events(
                    self.primary_dock,
                    self.graphics,
                    self.dock_model,
                    self.shell,
                    budget.allowance(32),
                )?;
                if outcome.animation_tick {
                    self.pending_frame = Some(FrameTrigger::AnimationTick);
                }
                outcome.drained_events
            }
            Source::Settings => {
                let change =
                    settings_events::drain_settings_event(&mut self.settings_context());
                if change.is_some_and(PresentationChange::requests_frame) {
                    self.request_frame();
                }
                return Ok(usize::from(change.is_some()));
            }
            Source::Switcher => self
                .shell
                .drain_switcher_events_up_to(self.graphics, budget.allowance(8)),
            Source::Monitors => {
                let outcome = self
                    .shell
                    .drain_monitor_dock_events_up_to(self.graphics, budget.allowance(8))?;
                for action in outcome.actions {
                    dock_events::execute_dock_action(
                        action,
                        self.primary_dock,
                        self.graphics,
                        self.dock_model,
                        self.shell,
                    )?;
                }
                outcome.drained_events
            }
        };
        if count != 0 {
            self.request_frame();
        }
        Ok(count)
    }

    pub(super) fn schedule_event_continuation(&mut self) {
        if self.continuation_queued {
            return;
        }
        self.continuation_queued = post_runtime_continuation();
        if !self.continuation_queued {
            lotus_windows::diagnostics::record_message(
                "runtime.continuation_wake_failed",
                "pending UI work will resume on the next native message",
            );
        }
    }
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
        self.remaining.min(quantum)
    }

    fn consume(&mut self, processed: usize) {
        self.remaining = self.remaining.saturating_sub(processed);
    }

    fn exhausted(&self) -> bool {
        self.remaining == 0 || self.started.elapsed() >= Self::MAX_TIME
    }
}
