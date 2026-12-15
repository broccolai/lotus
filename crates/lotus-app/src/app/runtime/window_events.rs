use std::time::Instant;

use lotus_windows::graphics::DeviceState;
use lotus_windows::responsiveness::{METRICS, TrackerUiPhase};
use lotus_windows::window::DockEvent;
use lotus_windows::window_tracker::{WindowTracker, WindowTrackerEvent};

use super::dock_events;
use super::presentation::present_dock_change;
use crate::app::modules::ModuleHost;
use crate::app::primary_dock::PrimaryDock;
use crate::app::settings_persistence::SettingsPersistence;
use crate::app::{AppError, DockRuntime};

pub(super) struct WindowDrainOutcome {
    pub(super) animation_tick: bool,
    pub(super) drained_events: usize,
}

pub(super) fn drain_window_events(
    primary_dock: &mut PrimaryDock,
    graphics: &mut DeviceState,
    dock_model: &mut DockRuntime,
    auxiliary: &mut ModuleHost,
    settings_persistence: &SettingsPersistence,
    limit: usize,
) -> Result<WindowDrainOutcome, AppError> {
    const SOURCE_QUANTUM: usize = 8;

    let events = primary_dock.drain_events_up_to(limit.min(SOURCE_QUANTUM));
    let mut drained_events = events.len();
    let animation_tick = events
        .iter()
        .any(|event| matches!(event, DockEvent::AnimationFrame));
    for event in events {
        complete_after_graphics_loss(
            dock_events::handle_window_event(
                event,
                primary_dock,
                graphics,
                dock_model,
                auxiliary,
                settings_persistence,
            ),
            graphics,
        )?;
    }

    let remaining = limit.saturating_sub(drained_events);
    drained_events += auxiliary.drain_launcher_events_up_to(
        primary_dock.window(),
        dock_model,
        graphics,
        remaining.min(SOURCE_QUANTUM),
    )?;

    let remaining = limit.saturating_sub(drained_events);
    drained_events += auxiliary.drain_context_menu_events_up_to(
        primary_dock.window().handle(),
        graphics,
        dock_model,
        settings_persistence,
        remaining.min(SOURCE_QUANTUM),
    )?;

    let remaining = limit.saturating_sub(drained_events);
    drained_events += auxiliary.drain_status_events_up_to(
        primary_dock.window(),
        dock_model,
        graphics,
        remaining.min(SOURCE_QUANTUM),
    )?;
    Ok(WindowDrainOutcome {
        animation_tick,
        drained_events,
    })
}

fn complete_after_graphics_loss<T>(
    result: Result<T, AppError>,
    graphics: &mut DeviceState,
) -> Result<Option<T>, AppError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.defer_for_graphics_recovery(graphics) => Ok(None),
        Err(error) => Err(error),
    }
}

pub(super) struct TrackerEventContext<'a> {
    pub(super) primary_dock: &'a mut PrimaryDock,
    pub(super) graphics: &'a mut DeviceState,
    pub(super) window_tracker: &'a mut WindowTracker,
    pub(super) dock_model: &'a mut DockRuntime,
    pub(super) auxiliary: &'a mut ModuleHost,
}

#[derive(Clone, Copy, Default)]
pub(super) struct TrackerMessageOutcome {
    pub(super) monitor_sync: bool,
    pub(super) frame: bool,
}

pub(super) fn drain_tracker_snapshot(
    context: &mut TrackerEventContext<'_>,
) -> Result<TrackerMessageOutcome, AppError> {
    let Some(event) =
        measure_tracker_ui_phase(TrackerUiPhase::PublishedSnapshotObservation, || {
            context.window_tracker.drain_published_snapshot()
        })?
    else {
        return Ok(TrackerMessageOutcome::default());
    };
    if event == WindowTrackerEvent::FullscreenRefreshed {
        measure_tracker_ui_phase(TrackerUiPhase::DockModelRebuildForegroundUpdate, || {
            let foreground = lotus_windows::activation::foreground_window();
            context.dock_model.record_foreground(foreground);
            context.auxiliary.record_switcher_foreground(
                foreground,
                context.window_tracker.current_windows(),
            );
        });
    }
    if event == WindowTrackerEvent::SnapshotRefreshed {
        let previous_size = context.dock_model.scene().desired_size();
        let windows = context.window_tracker.current_windows();
        context.dock_model.prune_recent_windows(windows);
        let applications = context.auxiliary.reconcile_application_view(
            windows,
            context.dock_model.settings(),
            context.window_tracker.window_revision(),
        );
        measure_tracker_ui_phase(TrackerUiPhase::DockModelRebuildForegroundUpdate, || {
            context.dock_model.rebuild(windows, applications.clone());
            context
                .dock_model
                .record_foreground(lotus_windows::activation::foreground_window());
        });
        measure_tracker_ui_phase(TrackerUiPhase::SwitcherReconciliation, || {
            complete_after_graphics_loss(
                context.auxiliary.reconcile_switcher_windows(
                    windows,
                    applications,
                    context.graphics,
                ),
                context.graphics,
            )
        })?;
        measure_tracker_ui_phase(TrackerUiPhase::VisiblePickerReconciliation, || {
            complete_after_graphics_loss(
                context
                    .auxiliary
                    .reconcile_visible_window_picker(context.dock_model, context.graphics),
                context.graphics,
            )
        })?;
        if context.dock_model.scene().desired_size() != previous_size {
            measure_tracker_ui_phase(
                TrackerUiPhase::PresentationStatusSynchronization,
                || {
                    complete_after_graphics_loss(
                        present_dock_change(
                            context.primary_dock,
                            context.graphics,
                            context.auxiliary,
                            context.dock_model,
                        ),
                        context.graphics,
                    )
                },
            )?;
        }
        context.primary_dock.invalidate();
    }
    Ok(TrackerMessageOutcome {
        monitor_sync: true,
        frame: event == WindowTrackerEvent::SnapshotRefreshed,
    })
}

fn measure_tracker_ui_phase<T>(phase: TrackerUiPhase, operation: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let result = operation();
    METRICS.record_tracker_ui_phase(phase, started.elapsed());
    result
}
