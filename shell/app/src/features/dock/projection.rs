use lotus_core::application::ApplicationCatalogSnapshot;
use lotus_core::dock::DockItem;
use lotus_core::settings::{DockSettings, DockZone};
use lotus_media::{MediaSessionId, MediaSnapshot};
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_ui::icon::RasterIcon;

use super::SceneDockItem;
use crate::error::AppError;
use crate::presentation::visuals::{
    DockAnchor, DockIcon, DockMetrics, MediaItem, MediaSymbols,
};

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

pub(super) fn scene_items(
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

pub(super) fn media_item(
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

pub(super) fn media_source_matches_item(
    source_id: &str,
    item: &DockItem,
    catalog: &ApplicationCatalogSnapshot,
) -> bool {
    catalog.key_for_external_identifier(source_id).as_ref() == Some(&item.application_key)
}

pub(crate) fn metrics(settings: &DockSettings) -> Result<DockMetrics, AppError> {
    DockMetrics::new(
        settings.icon_size,
        settings.item_spacing,
        settings.horizontal_padding,
        settings.vertical_padding,
    )
    .ok_or(AppError::InvalidScene)
}

pub(crate) const fn dock_anchor(zone: DockZone) -> DockAnchor {
    match zone {
        DockZone::Left => DockAnchor::Left,
        DockZone::Center => DockAnchor::Center,
        DockZone::Right => DockAnchor::Right,
    }
}
