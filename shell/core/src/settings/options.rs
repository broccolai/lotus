//! Typed settings projections over Lotus's flat settings file.

use serde::{Deserialize, Serialize};

use super::{DockSettings, DockZone, UpdateChannel};

// Use the persisted field names so each projection can only modify its own settings.
macro_rules! options {
    ($name:ident, $get:ident, $set:ident { $($field:ident: $ty:ty),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
        #[allow(clippy::struct_excessive_bools, reason = "the preferences are independent")]
        pub struct $name {
            $(pub $field: $ty,)+
        }

        impl DockSettings {
            pub const fn $get(&self) -> $name {
                $name { $($field: self.$field,)+ }
            }

            pub const fn $set(&mut self, options: $name) {
                $(self.$field = options.$field;)+
            }
        }

        impl $name {
            /// Keep edited fields and take the latest saved values for the other fields.
            #[must_use]
            pub fn rebase(self, baseline: Self, current: Self) -> Self {
                Self {
                    $($field: if self.$field == baseline.$field {
                        current.$field
                    } else {
                        self.$field
                    },)+
                }
            }
        }
    };
}

options!(
    GeneralOptions,
    general_options,
    set_general_options {
        show_unpinned_running_apps: bool,
        alt_tab_enabled: bool,
        tiling_enabled: bool,
        tile_gap: u32,
        tile_margin: u32,
        update_channel: UpdateChannel,
    }
);

impl GeneralOptions {
    pub const TILE_SPACING: (u32, u32) = (0, 32);
}

options!(
    TaskbarOptions,
    taskbar_options,
    set_taskbar_options {
        show_app_dock: bool,
        hide_when_fullscreen: bool,
        auto_hide_dock: bool,
        show_on_all_monitors: bool,
        show_desktop_button: bool,
        show_running_indicators: bool,
        show_other_display_indicators: bool,
        show_app_badges: bool,
        dock_zone: DockZone,
        icon_size: u32,
        item_spacing: u32,
        horizontal_padding: u32,
        vertical_padding: u32,
        bottom_offset: u32,
        screen_edge_inset: u32,
    }
);

impl TaskbarOptions {
    pub const ICON_SIZE: (u32, u32) = (24, 72);
    pub const ITEM_SPACING: (u32, u32) = (2, 24);
    pub const HORIZONTAL_PADDING: (u32, u32) = (4, 48);
    pub const VERTICAL_PADDING: (u32, u32) = (4, 32);
    pub const EDGE_OFFSET: (u32, u32) = (0, 96);
}

options!(
    StatusOptions,
    status_options,
    set_status_options {
        show_system_status: bool,
        system_status_zone: DockZone,
        show_volume_status: bool,
        show_hdr_status: bool,
        show_network_status: bool,
        show_background_apps_status: bool,
        show_date_time_status: bool,
        show_date_in_status: bool,
        use_24_hour_time: bool,
        show_media_controls: bool,
        show_media_metadata: bool,
        media_zone: DockZone,
    }
);

options!(
    SearchOptions,
    search_options,
    set_search_options {
        search_enabled: bool,
        search_open_with_windows_key: bool,
        search_result_limit: u32,
    }
);

impl SearchOptions {
    pub const RESULT_LIMIT: (u32, u32) = (1, 8);
}

options!(
    SetupOptions,
    setup_options,
    set_setup_options {
        dock_zone: DockZone,
        media_zone: DockZone,
        system_status_zone: DockZone,
        auto_hide_dock: bool,
        show_media_controls: bool,
        show_on_all_monitors: bool,
    }
);
