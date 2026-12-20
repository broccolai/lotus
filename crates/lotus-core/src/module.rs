use crate::settings::DockSettings;

/// Features with runtime resources to reconcile when preferences change.
/// Dock and status item visibility are handled by scene updates.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ModuleSet {
    pub search: bool,
    pub alt_tab: bool,
    pub media: bool,
    pub status: bool,
}

impl ModuleSet {
    pub fn from_settings(settings: &DockSettings) -> Self {
        Self {
            search: settings.search_enabled,
            alt_tab: settings.alt_tab_enabled,
            media: settings.show_media_controls,
            status: settings.show_system_status,
        }
    }
}
