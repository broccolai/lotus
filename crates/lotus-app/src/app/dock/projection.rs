use lotus_core::application::{
    PinnedApplicationAssignment, RegisteredApplication, WindowApplicationAssignments,
};
use lotus_core::dock::DockItem;
use lotus_core::settings::{DockSettings, DockZone};
use lotus_core::window::WindowInfo;
use lotus_dock::model::project_snapshot;
use lotus_media::{MediaSessionId, MediaSnapshot};
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_ui::icon::RasterIcon;
use lotus_windows::search_catalog::ApplicationCatalogSnapshot;

use super::SceneDockItem;
use crate::app::AppError;
use crate::app::visuals::{
    DockAnchor, DockIcon, DockMetrics, MediaItem, MediaSymbols, SystemStatusItem,
    SystemStatusKind,
};

pub(in crate::app) struct StatusSnapshot {
    pub(super) advanced_color_label: String,
    pub(super) ethernet: bool,
    pub(super) date: String,
    pub(super) time: String,
}

type Activities = std::collections::HashMap<
    lotus_core::window::TrackedWindowKey,
    lotus_dock::activity::Activity,
>;

pub(super) fn group_activity(
    source: &DockItem,
    activity: &Activities,
    show_badges: bool,
) -> lotus_dock::activity::Activity {
    lotus_dock::activity::Activity::group(
        source
            .windows
            .iter()
            .filter_map(|window| activity.get(&window.key())),
        show_badges,
    )
}

pub(in crate::app) fn scene_items(
    items: &[DockItem],
    icons: &[Option<RasterIcon>],
    settings: &DockSettings,
    activity: &Activities,
) -> Vec<SceneDockItem> {
    if !settings.show_app_dock {
        return Vec::new();
    }
    items
        .iter()
        .zip(icons)
        .enumerate()
        .filter_map(|(source_index, (source, icon))| {
            let mut item = SceneDockItem::with_source_index(
                source_index,
                DockIcon::Raster(icon.clone()?),
            );
            item.set_identity(source.id.as_str());
            item.activity = group_activity(source, activity, settings.show_app_badges);
            item.set_running(source.is_running() && settings.show_running_indicators);
            Some(item)
        })
        .collect()
}

pub(in crate::app) fn media_item(
    snapshot: &MediaSnapshot,
    session: MediaSessionId,
    artwork: DockIcon,
    show_metadata: bool,
) -> MediaItem {
    MediaItem {
        session,
        source_id: snapshot.source_id.clone(),
        title: snapshot.title.clone(),
        artist: snapshot.artist.clone(),
        show_metadata,
        artwork,
        controls: snapshot.controls,
        playback: snapshot.playback,
        symbols: MediaSymbols {
            previous: EmbeddedIcon::FluentPrevious,
            play: EmbeddedIcon::FluentPlay,
            pause: EmbeddedIcon::FluentPause,
            next: EmbeddedIcon::FluentNext,
        },
    }
}

pub(in crate::app) fn status_items(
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

pub(in crate::app) fn projected_items(
    settings: &DockSettings,
    windows: &[WindowInfo],
    assignments: &WindowApplicationAssignments,
    applications: &[RegisteredApplication],
    pinned_applications: &[PinnedApplicationAssignment],
) -> Vec<DockItem> {
    project_snapshot(
        settings,
        windows,
        assignments,
        applications,
        pinned_applications,
    )
}

pub(in crate::app) fn media_source_matches_item(
    source_id: &str,
    item: &DockItem,
    catalog: &ApplicationCatalogSnapshot,
) -> bool {
    catalog.key_for_external_identifier(source_id).as_ref() == Some(&item.application_key)
}

pub(in crate::app) fn metrics(settings: &DockSettings) -> Result<DockMetrics, AppError> {
    DockMetrics::new(
        settings.icon_size,
        settings.item_spacing,
        settings.horizontal_padding,
        settings.vertical_padding,
    )
    .ok_or(AppError::InvalidScene)
}

pub(in crate::app) const fn dock_anchor(zone: DockZone) -> DockAnchor {
    match zone {
        DockZone::Left => DockAnchor::Left,
        DockZone::Center => DockAnchor::Center,
        DockZone::Right => DockAnchor::Right,
    }
}
