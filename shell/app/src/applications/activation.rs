use lotus_core::activation::{ActivationDecision, decide_activation};
use lotus_core::dock::DockItem;
use lotus_core::window::{TrackedWindowKey, WindowId, WindowInfo};
use lotus_windows::applications::activation::{
    ActivationCompletion, ActivationError, execute_activation, focus_window,
    force_window_close, poll_restore, request_window_close, switch_window,
    take_force_close_failures,
};
use lotus_windows::system::dialog::show_error;

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ActivationOutcome {
    Focused(TrackedWindowKey),
    Minimized,
    Launched,
    TargetDisappeared,
    NoLiveTarget,
    ForegroundDenied,
    CloseRequested,
    AlreadyClosed,
    Requested,
}

impl ActivationOutcome {
    pub(crate) const fn focused_key(&self) -> Option<TrackedWindowKey> {
        match self {
            Self::Focused(key) => Some(*key),
            Self::Minimized
            | Self::Launched
            | Self::TargetDisappeared
            | Self::NoLiveTarget
            | Self::ForegroundDenied
            | Self::CloseRequested
            | Self::AlreadyClosed
            | Self::Requested => None,
        }
    }
}

pub(crate) fn poll_close_failures(owner: lotus_windows::WindowHandle) {
    poll_restore();
    let failures = take_force_close_failures();
    let Some(first) = failures.first() else {
        return;
    };
    for failure in &failures {
        lotus_windows::diagnostics::record_message(
            "activation.force_close",
            &format!("window={:?} error={}", failure.window, failure.error),
        );
    }
    let message = if failures.len() == 1 {
        format!(
            "Lotus could not force close that window.\n\n{}",
            first.error
        )
    } else {
        format!(
            "Lotus could not force close {} windows.\n\n{}",
            failures.len(),
            first.error
        )
    };
    show_error(owner, "Lotus", &message);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NativeOutcome {
    Completed,
    Disappeared,
    ForegroundDenied,
    Requested,
}

pub(crate) fn activate_exact(
    key: TrackedWindowKey,
) -> Result<ActivationOutcome, ActivationError> {
    activate_exact_with(key, focus_window)
}

pub(crate) fn commit_task_switch(
    key: TrackedWindowKey,
) -> Result<ActivationOutcome, ActivationError> {
    activate_exact_with(key, switch_window)
}

pub(crate) fn launch(item: &DockItem) -> Result<ActivationOutcome, ActivationError> {
    if item.launch.is_none() {
        return focus_application(item, None);
    }
    execute_activation(ActivationDecision::Launch, item).map(
        |completion| match completion {
            ActivationCompletion::Completed => ActivationOutcome::Launched,
            ActivationCompletion::Requested => ActivationOutcome::Requested,
        },
    )
}

pub(crate) fn activate_application(
    item: &DockItem,
    foreground: Option<WindowId>,
) -> Result<ActivationOutcome, ActivationError> {
    activate_application_with(
        item,
        lotus_windows::applications::activation::task_foreground(item, foreground),
        |decision| native_activation(decision, item),
        || native_activation(ActivationDecision::Launch, item),
    )
}

pub(crate) fn focus_application(
    item: &DockItem,
    preferred: Option<TrackedWindowKey>,
) -> Result<ActivationOutcome, ActivationError> {
    focus_application_with(
        item,
        preferred,
        &mut |decision| native_activation(decision, item),
        &mut || native_activation(ActivationDecision::Launch, item),
    )
}

fn focus_application_with(
    item: &DockItem,
    preferred: Option<TrackedWindowKey>,
    operation: &mut impl FnMut(
        ActivationDecision<TrackedWindowKey>,
    ) -> Result<NativeOutcome, ActivationError>,
    launch: &mut impl FnMut() -> Result<NativeOutcome, ActivationError>,
) -> Result<ActivationOutcome, ActivationError> {
    let keys = item.windows.iter().map(WindowInfo::key).collect::<Vec<_>>();
    let first = preferred
        .filter(|key| keys.contains(key))
        .or_else(|| keys.first().copied());
    let Some(first) = first else {
        return no_live_application_outcome(item, launch);
    };
    focus_recorded_windows(&keys, first, operation)
}

pub(crate) fn request_close(
    key: TrackedWindowKey,
    force: bool,
) -> Result<ActivationOutcome, ActivationError> {
    request_close_with(key, force, native_close)
}

fn activate_exact_with(
    key: TrackedWindowKey,
    operation: impl FnOnce(TrackedWindowKey) -> Result<ActivationCompletion, ActivationError>,
) -> Result<ActivationOutcome, ActivationError> {
    match operation(key)
        .map(native_completion)
        .or_else(classify_native_error)?
    {
        NativeOutcome::Completed => Ok(ActivationOutcome::Focused(key)),
        NativeOutcome::Disappeared => {
            record_stale_target(
                "activation.stale_target",
                "recorded window target is no longer current",
            );
            Ok(ActivationOutcome::TargetDisappeared)
        }
        NativeOutcome::ForegroundDenied => Ok(ActivationOutcome::ForegroundDenied),
        NativeOutcome::Requested => Ok(ActivationOutcome::Requested),
    }
}

fn activate_application_with(
    item: &DockItem,
    foreground: Option<WindowId>,
    mut operation: impl FnMut(
        ActivationDecision<TrackedWindowKey>,
    ) -> Result<NativeOutcome, ActivationError>,
    mut launch: impl FnMut() -> Result<NativeOutcome, ActivationError>,
) -> Result<ActivationOutcome, ActivationError> {
    let keys = item.windows.iter().map(WindowInfo::key).collect::<Vec<_>>();
    let foreground =
        foreground.and_then(|id| keys.iter().copied().find(|key| key.id == id));
    match decide_activation(&keys, foreground.as_ref()) {
        ActivationDecision::Launch => no_live_application_outcome(item, &mut launch),
        ActivationDecision::Minimize(key) => {
            match operation(ActivationDecision::Minimize(key))? {
                NativeOutcome::Completed => Ok(ActivationOutcome::Minimized),
                NativeOutcome::ForegroundDenied => Ok(ActivationOutcome::ForegroundDenied),
                NativeOutcome::Requested => Ok(ActivationOutcome::Requested),
                NativeOutcome::Disappeared => {
                    record_stale_target(
                        "activation.stale_target",
                        "recorded foreground target is no longer current",
                    );
                    focus_recorded_windows(&keys, key, &mut operation)
                }
            }
        }
        ActivationDecision::Focus(first) => {
            focus_recorded_windows(&keys, first, &mut operation)
        }
    }
}

fn focus_recorded_windows(
    keys: &[TrackedWindowKey],
    first: TrackedWindowKey,
    operation: &mut impl FnMut(
        ActivationDecision<TrackedWindowKey>,
    ) -> Result<NativeOutcome, ActivationError>,
) -> Result<ActivationOutcome, ActivationError> {
    for key in
        std::iter::once(first).chain(keys.iter().copied().filter(|key| *key != first))
    {
        match operation(ActivationDecision::Focus(key))? {
            NativeOutcome::Completed => {
                if key != first {
                    lotus_windows::diagnostics::record_diagnostic(
                        "activation.application_fallback",
                        "focused another live window for the application",
                    );
                }
                return Ok(ActivationOutcome::Focused(key));
            }
            NativeOutcome::Disappeared => record_stale_target(
                "activation.stale_target",
                "recorded application target is no longer current",
            ),
            NativeOutcome::ForegroundDenied => {
                return Ok(ActivationOutcome::ForegroundDenied);
            }
            NativeOutcome::Requested => return Ok(ActivationOutcome::Requested),
        }
    }

    // A stale snapshot is not evidence that the app needs launching. Native rejection
    // requests a tracker refresh; only a snapshot with no windows may launch a pin.
    Ok(ActivationOutcome::TargetDisappeared)
}

fn no_live_application_outcome(
    item: &DockItem,
    launch: &mut impl FnMut() -> Result<NativeOutcome, ActivationError>,
) -> Result<ActivationOutcome, ActivationError> {
    if item.is_pinned {
        return launch_outcome(launch);
    }
    lotus_windows::diagnostics::record_diagnostic(
        "activation.no_live_target",
        "unpinned application had no current live window",
    );
    Ok(ActivationOutcome::NoLiveTarget)
}

fn launch_outcome(
    launch: &mut impl FnMut() -> Result<NativeOutcome, ActivationError>,
) -> Result<ActivationOutcome, ActivationError> {
    match launch()? {
        NativeOutcome::Completed => Ok(ActivationOutcome::Launched),
        NativeOutcome::Disappeared => Ok(ActivationOutcome::NoLiveTarget),
        NativeOutcome::ForegroundDenied => Ok(ActivationOutcome::ForegroundDenied),
        NativeOutcome::Requested => Ok(ActivationOutcome::Requested),
    }
}

fn request_close_with(
    key: TrackedWindowKey,
    force: bool,
    operation: impl FnOnce(TrackedWindowKey, bool) -> Result<NativeOutcome, ActivationError>,
) -> Result<ActivationOutcome, ActivationError> {
    match operation(key, force)? {
        NativeOutcome::Completed => Ok(ActivationOutcome::CloseRequested),
        NativeOutcome::Disappeared => {
            lotus_windows::diagnostics::record_diagnostic(
                "activation.already_completed_close",
                "window disappeared before close could be delivered",
            );
            Ok(ActivationOutcome::AlreadyClosed)
        }
        NativeOutcome::ForegroundDenied => Ok(ActivationOutcome::ForegroundDenied),
        NativeOutcome::Requested => Ok(ActivationOutcome::Requested),
    }
}

fn native_activation(
    decision: ActivationDecision<TrackedWindowKey>,
    item: &DockItem,
) -> Result<NativeOutcome, ActivationError> {
    execute_activation(decision, item)
        .map(native_completion)
        .or_else(classify_native_error)
}

const fn native_completion(completion: ActivationCompletion) -> NativeOutcome {
    match completion {
        ActivationCompletion::Completed => NativeOutcome::Completed,
        ActivationCompletion::Requested => NativeOutcome::Requested,
    }
}

fn native_close(
    key: TrackedWindowKey,
    force: bool,
) -> Result<NativeOutcome, ActivationError> {
    let result = if force {
        force_window_close(key).map(native_completion)
    } else {
        request_window_close(key).map(|()| NativeOutcome::Completed)
    };
    result.or_else(classify_native_error)
}

fn classify_native_error(error: ActivationError) -> Result<NativeOutcome, ActivationError> {
    match error {
        ActivationError::MissingWindow(_) => Ok(NativeOutcome::Disappeared),
        error @ (ActivationError::IdentityMismatch { .. }
        | ActivationError::RetiredWindow(_)) => {
            record_stale_target("activation.identity_mismatch", &error.to_string());
            Ok(NativeOutcome::Disappeared)
        }
        ActivationError::ForegroundDenied(_) => Ok(NativeOutcome::ForegroundDenied),
        error => Err(error),
    }
}

fn record_stale_target(context: &'static str, message: &str) {
    lotus_windows::diagnostics::record_diagnostic(context, message);
}
