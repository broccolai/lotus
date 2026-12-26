use std::sync::Arc;

use lotus_core::dock::DockItem;
use lotus_core::window::{TrackedWindowKey, WindowInfo};
use lotus_windows::applications::restore_group::{self, RestoreState};
use lotus_windows::diagnostics::{record_diagnostic, record_error};

use crate::applications::activation::{ActivationOutcome, activate_exact};

pub(super) fn snapshot(item: &DockItem) -> Option<Arc<[TrackedWindowKey]>> {
    if item.windows.len() < 2 {
        return None;
    }

    let windows: Vec<_> = item
        .windows
        .iter()
        .filter(|window| !window.taskbar_suppressed)
        .map(WindowInfo::key)
        .filter(|&key| restore_group::state(key).is_some())
        .collect();
    (windows.len() >= 2).then(|| windows.into())
}

pub(super) fn restore(item: &DockItem, windows: &[TrackedWindowKey]) {
    // Prefer a window that needs an activating restore for the one exact switch.
    // Keep menu order for ties, even if a tracker refresh reordered the group.
    let mut primary = None;
    for &key in windows {
        if !item
            .windows
            .iter()
            .any(|w| !w.taskbar_suppressed && w.key() == key)
        {
            continue;
        }
        let Some(state) = restore_group::state(key) else {
            continue;
        };
        let secondary = match primary {
            None => {
                primary = Some((key, state));
                continue;
            }
            Some((previous, RestoreState::Normal)) if state == RestoreState::Maximized => {
                primary = Some((key, state));
                previous
            }
            Some(_) => key,
        };
        if let Err(error) = restore_group::restore_secondary(secondary) {
            record_error("activation.restore_group_secondary", &error);
        }
    }

    if let Some((key, _)) = primary
        && restore_group::state(key).is_some()
    {
        match activate_exact(key) {
            Ok(ActivationOutcome::ForegroundDenied) => record_diagnostic(
                "activation.restore_group_denied",
                "Windows denied the group foreground request",
            ),
            Err(error) => record_error("activation.restore_group", &error),
            Ok(_) => {}
        }
    }
}
