use super::{DockSettings, ModuleSet};

/// Runtime consumers of a committed preference change. Version metadata and
/// the update channel are read on demand and need no presentation work.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SettingsChanges {
    pub appearance: bool,
    pub icons: bool,
    pub mascot: bool,
    pub pins: bool,
    pub catalog: bool,
    pub items: bool,
    pub scene: bool,
    pub media: bool,
    pub input: bool,
    pub lifecycle: bool,
    pub launcher: bool,
    pub switcher: bool,
    pub picker: bool,
}

impl SettingsChanges {
    pub fn between(old: &DockSettings, new: &DockSettings) -> Self {
        let appearance = old.background_color != new.background_color
            || old.foreground_color != new.foreground_color
            || old.accent_color != new.accent_color
            || old.interface_font != new.interface_font
            || old.corner_radius != new.corner_radius
            || old.use_acrylic != new.use_acrylic
            || old.background_opacity.to_bits() != new.background_opacity.to_bits();
        let icons = old.application_icon_overrides != new.application_icon_overrides;
        let names = old.application_name_overrides != new.application_name_overrides;
        let hidden = old.hidden_executables != new.hidden_executables;
        let pins = old.pinned_apps != new.pinned_apps;
        let catalog = pins || hidden || old.item_order != new.item_order;
        let items =
            catalog || old.show_unpinned_running_apps != new.show_unpinned_running_apps;
        let input = old.search_enabled != new.search_enabled
            || old.search_open_with_windows_key != new.search_open_with_windows_key
            || old.alt_tab_enabled != new.alt_tab_enabled;
        Self {
            appearance,
            icons,
            mascot: old.mascot_image_path != new.mascot_image_path,
            pins,
            catalog,
            items,
            scene: appearance
                || old.taskbar_options() != new.taskbar_options()
                || old.status_options() != new.status_options(),
            media: items
                || icons
                || old.icon_size != new.icon_size
                || old.show_media_controls != new.show_media_controls
                || old.show_media_metadata != new.show_media_metadata
                || old.media_zone != new.media_zone
                || old.dock_zone != new.dock_zone,
            input,
            lifecycle: input
                || ModuleSet::from_settings(old) != ModuleSet::from_settings(new)
                || old.show_date_time_status != new.show_date_time_status,
            launcher: appearance
                || icons
                || old.search_result_limit != new.search_result_limit
                || old.use_24_hour_time != new.use_24_hour_time,
            switcher: appearance || icons || names || hidden,
            picker: appearance
                || icons
                || items
                || old.window_picker_style != new.window_picker_style,
        }
    }

    pub const fn dock(self) -> bool {
        self.scene || self.items || self.icons || self.mascot
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ApplicationIconOverride;

    #[test]
    fn icon_overrides_reach_every_consumer() {
        let old = DockSettings::default();
        let mut next = old.clone();
        next.application_icon_overrides
            .push(ApplicationIconOverride {
                id: "app".into(),
                image_path: "icon.png".into(),
                ..ApplicationIconOverride::default()
            });
        let icons = SettingsChanges::between(&old, &next);
        assert!(
            icons.dock() && icons.launcher && icons.switcher && icons.picker && icons.media
        );
    }
}
