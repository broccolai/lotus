use lotus_core::settings::DockSettings;
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_windows::WindowHandle;
use lotus_windows::system::clock::local_date_time;
use lotus_windows::system::{advanced_color, network};

use crate::presentation::visuals::{SystemStatusItem, SystemStatusKind};

pub(super) fn status_items(
    settings: &DockSettings,
    owner: WindowHandle,
) -> Vec<SystemStatusItem> {
    if !settings.show_system_status {
        return Vec::new();
    }
    let (mut date, time) = if settings.show_date_time_status {
        local_date_time(settings.use_24_hour_time)
    } else {
        (String::new(), String::new())
    };
    if !settings.show_date_in_status {
        date.clear();
    }
    let snapshot = StatusSnapshot {
        advanced_color_label: if settings.show_hdr_status {
            advanced_color::state(owner)
                .unwrap_or(advanced_color::AdvancedColorState::Sdr)
                .label()
                .to_owned()
        } else {
            String::new()
        },
        ethernet: settings.show_network_status
            && matches!(
                network::connection_kind(),
                network::NetworkConnectionKind::Ethernet
            ),
        date,
        time,
    };
    project(settings, &snapshot)
}

pub(crate) fn docked_status_items(
    settings: &DockSettings,
    owner: WindowHandle,
) -> Vec<SystemStatusItem> {
    if settings.system_status_zone == settings.dock_zone {
        status_items(settings, owner)
    } else {
        Vec::new()
    }
}

pub(crate) struct StatusSnapshot {
    pub(crate) advanced_color_label: String,
    pub(crate) ethernet: bool,
    pub(crate) date: String,
    pub(crate) time: String,
}

pub(crate) fn project(
    settings: &DockSettings,
    snapshot: &StatusSnapshot,
) -> Vec<SystemStatusItem> {
    if !settings.show_system_status {
        return Vec::new();
    }

    let mut items = Vec::with_capacity(5);
    if settings.show_volume_status {
        items.push(SystemStatusItem::icon(
            SystemStatusKind::Volume,
            EmbeddedIcon::FluentVolume,
        ));
    }
    if settings.show_hdr_status {
        items.push(SystemStatusItem::text(
            SystemStatusKind::AdvancedColor,
            &snapshot.advanced_color_label,
        ));
    }
    if settings.show_network_status {
        let item = if snapshot.ethernet {
            SystemStatusItem::symbol(SystemStatusKind::Network, '\u{E839}')
        } else {
            SystemStatusItem::icon(SystemStatusKind::Network, EmbeddedIcon::FluentNetwork)
        };
        items.push(item);
    }
    if settings.show_background_apps_status {
        items.push(SystemStatusItem::icon(
            SystemStatusKind::BackgroundApps,
            EmbeddedIcon::FluentTray,
        ));
    }
    if settings.show_date_time_status {
        items.push(SystemStatusItem::date_time(
            snapshot.time.clone(),
            snapshot.date.clone(),
        ));
    }
    items
}
