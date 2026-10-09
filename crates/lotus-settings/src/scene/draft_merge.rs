use lotus_core::settings::{DockSettings, merge_application_icon_overrides};

pub(super) fn merge(
    baseline: &DockSettings,
    draft: &DockSettings,
    applied: &DockSettings,
) -> DockSettings {
    // Construct every field explicitly so new preferences must choose a policy.
    macro_rules! preferences {
        ($($field:ident),* $(,)?) => {
            DockSettings {
                $($field: retain_change(&baseline.$field, &draft.$field, &applied.$field),)*
                application_icon_overrides: merge_application_icon_overrides(
                    &baseline.application_icon_overrides,
                    &draft.application_icon_overrides,
                    &applied.application_icon_overrides,
                ),
                notification_disabled_apps: applied.notification_disabled_apps.clone(),
                application_name_overrides: applied.application_name_overrides.clone(),
                hidden_executables: applied.hidden_executables.clone(),
                item_order: applied.item_order.clone(),
                pinned_apps: applied.pinned_apps.clone(),
                extra_fields: applied.extra_fields.clone(),
            }.normalized()
        };
    }

    preferences!(
        schema_version,
        onboarding_version,
        icon_size,
        item_spacing,
        horizontal_padding,
        vertical_padding,
        bottom_offset,
        screen_edge_inset,
        corner_radius,
        appearance_version,
        background_opacity,
        use_acrylic,
        background_color,
        accent_color,
        foreground_color,
        interface_font,
        mascot_image_path,
        show_app_dock,
        show_unpinned_running_apps,
        show_running_indicators,
        show_on_all_monitors,
        show_desktop_button,
        show_system_status,
        dock_zone,
        system_status_zone,
        show_volume_status,
        show_hdr_status,
        show_network_status,
        show_background_apps_status,
        show_date_time_status,
        show_date_in_status,
        use_24_hour_time,
        show_media_controls,
        show_media_metadata,
        media_zone,
        start_with_windows,
        update_channel,
        hide_when_fullscreen,
        auto_hide_dock,
        replace_windows_taskbar,
        exclusive_taskbar_replacement,
        search_enabled,
        search_open_with_windows_key,
        alt_tab_enabled,
        window_picker_style,
        notification_badge_style,
        search_result_limit,
    )
}

fn retain_change<T: Clone + PartialEq>(baseline: &T, draft: &T, applied: &T) -> T {
    if draft == baseline {
        applied.clone()
    } else {
        draft.clone()
    }
}
