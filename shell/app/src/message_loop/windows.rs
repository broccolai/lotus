use std::time::Instant;

use lotus_windows::applications::activation::foreground_window;
use lotus_windows::applications::window_tracker::{WindowTracker, WindowTrackerEvent};
use lotus_windows::diagnostics::responsiveness::{METRICS, TrackerUiPhase};
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::DockEvent;

use crate::ShellRuntime;
use crate::error::AppError;
use crate::features::dock::primary::PrimaryDock;
use crate::features::dock::{DockRuntime, events as dock_events};

pub(super) struct WindowDrainOutcome {
    pub(super) animation_tick: bool,
    pub(super) drained_events: usize,
}

pub(super) fn drain_window_events(
    primary_dock: &mut PrimaryDock,
    graphics: &mut DeviceState,
    dock_model: &mut DockRuntime,
    shell: &mut ShellRuntime,
    limit: usize,
) -> Result<WindowDrainOutcome, AppError> {
    const SOURCE_QUANTUM: usize = 8;

    let events = primary_dock.drain_events_up_to(dock_model, limit.min(SOURCE_QUANTUM));
    let mut drained_events = events.len();
    let animation_tick = events
        .iter()
        .any(|event| matches!(event, DockEvent::AnimationFrame));
    let revision = dock_model.interaction_revision();
    for event in events {
        // A reorder or DPI change can invalidate the rest of this native batch.
        if matches!(
            event,
            DockEvent::Wheel { .. }
                | DockEvent::Pointer(_)
                | DockEvent::ContextMenuRequested(_)
        ) && revision != dock_model.interaction_revision()
        {
            continue;
        }
        complete_after_graphics_loss(
            dock_events::handle_window_event(
                event,
                primary_dock,
                graphics,
                dock_model,
                shell,
            ),
            graphics,
        )?;
    }

    // An animation tick often has only dock work. Check each queue just before
    // draining it because an earlier handler can enqueue work for a later one.
    if drained_events < limit && shell.launcher.has_pending_events() {
        drained_events += shell.drain_launcher_events_up_to(
            primary_dock.window(),
            graphics,
            (limit - drained_events).min(SOURCE_QUANTUM),
        )?;
    }

    if drained_events < limit && shell.context_menu.has_pending_events() {
        drained_events += shell.drain_context_menu_events_up_to(
            primary_dock.window().handle(),
            graphics,
            dock_model,
            (limit - drained_events).min(SOURCE_QUANTUM),
        )?;
    }

    if drained_events < limit && shell.status.has_pending_events() {
        drained_events += shell.drain_status_events_up_to(
            primary_dock.window(),
            dock_model,
            graphics,
            (limit - drained_events).min(SOURCE_QUANTUM),
        )?;
    }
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
    pub(super) shell: &'a mut ShellRuntime,
}

#[derive(Clone, Copy, Default)]
pub(super) struct TrackerMessageOutcome {
    pub(super) monitor_sync: bool,
    pub(super) frame: bool,
}

pub(super) fn drain_tracker_snapshot(
    context: &mut TrackerEventContext<'_>,
) -> Result<TrackerMessageOutcome, AppError> {
    let previous = context.window_tracker.windows_snapshot();
    let previous_revision = context.window_tracker.window_revision();
    let previous_focus = context.window_tracker.foreground_revision();
    let Some(event) =
        measure_tracker_ui_phase(TrackerUiPhase::PublishedSnapshotObservation, || {
            context.window_tracker.drain_published_snapshot()
        })?
    else {
        return Ok(TrackerMessageOutcome::default());
    };
    let windows = context.window_tracker.current_windows();
    if previous_focus != context.window_tracker.foreground_revision() {
        context.shell.context_menu.cancel_peek();
    }
    let refreshed = event == WindowTrackerEvent::SnapshotRefreshed;
    let titles_only = refreshed
        && previous_focus == context.window_tracker.foreground_revision()
        && context.shell.applications.accept_title_changes(
            &previous,
            previous_revision,
            context.window_tracker,
        );
    let rebuild = (refreshed && !titles_only).then(|| {
        let previous_size = context.dock_model.scene().desired_size();
        context.dock_model.prune_recent_windows(windows);
        let applications = context
            .shell
            .reconcile_application_view(context.window_tracker);
        (previous_size, applications)
    });
    measure_tracker_ui_phase(TrackerUiPhase::DockModelRebuildForegroundUpdate, || {
        if let Some((_, applications)) = &rebuild {
            context.dock_model.rebuild(windows, applications.clone());
        } else if titles_only {
            context.dock_model.refresh_titles(windows);
        }
        let foreground = foreground_window();
        context.dock_model.record_foreground(foreground);
        context
            .shell
            .record_switcher_foreground(foreground, windows);
    });
    if refreshed {
        measure_tracker_ui_phase(TrackerUiPhase::SwitcherReconciliation, || {
            if let Some((_, applications)) = &rebuild {
                complete_after_graphics_loss(
                    context.shell.reconcile_switcher_windows(
                        windows,
                        applications.clone(),
                        context.graphics,
                    ),
                    context.graphics,
                )?;
            } else {
                context.shell.switcher.refresh_titles(windows);
            }
            Ok::<_, AppError>(())
        })?;
        measure_tracker_ui_phase(TrackerUiPhase::VisiblePickerReconciliation, || {
            complete_after_graphics_loss(
                context
                    .shell
                    .reconcile_visible_window_picker(context.dock_model, context.graphics),
                context.graphics,
            )
        })?;
    }
    if let Some((previous_size, _)) = rebuild {
        if context.dock_model.scene().desired_size() != previous_size {
            measure_tracker_ui_phase(TrackerUiPhase::DockResize, || {
                complete_after_graphics_loss(
                    context
                        .primary_dock
                        .resize_for_model(context.graphics, context.dock_model),
                    context.graphics,
                )
            })?;
        }
        context.primary_dock.invalidate();
    }
    Ok(TrackerMessageOutcome {
        monitor_sync: true,
        frame: refreshed,
    })
}

fn measure_tracker_ui_phase<T>(phase: TrackerUiPhase, operation: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let result = operation();
    METRICS.record_tracker_ui_phase(phase, started.elapsed());
    result
}
