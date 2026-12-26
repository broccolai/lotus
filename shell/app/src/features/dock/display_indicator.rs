use lotus_core::dock::DockItem;
use lotus_core::window::TrackedWindowKey;

/// Use the dock's cached placement snapshot. A missing or stale entry cannot
/// rule out a local window, so keep the ordinary running mark in that case.
pub(crate) fn only_on_other_displays(
    source: &DockItem,
    mut on_this_display: impl FnMut(TrackedWindowKey) -> Option<bool>,
) -> bool {
    source.is_running()
        && source
            .windows
            .iter()
            .all(|window| on_this_display(window.key()) == Some(false))
}
