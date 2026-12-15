use std::time::Instant;

use lotus_core::application::ApplicationIdentity;
use lotus_core::dock::DockItem;
use lotus_core::settings::DockSettings;
use lotus_settings::scene::SettingsApplicationRecord;
use lotus_windows::icon_hydrator::{SettingsIconRequest, SettingsIconTarget};
use lotus_windows::responsiveness::{LayoutOperation, METRICS};
use lotus_windows::search_catalog::ApplicationCatalogSnapshot;

use super::SettingsRuntime;

pub(super) const PREVIEW_ICON_PIXEL_SIZE: u32 = 96;

pub(in crate::app) fn application_records(
    snapshot: &ApplicationCatalogSnapshot,
    dock_items: &[DockItem],
    settings: &DockSettings,
) -> Vec<SettingsApplicationRecord> {
    let mut applications = snapshot
        .applications
        .iter()
        .map(|application| {
            SettingsApplicationRecord::from_registered(application, settings)
        })
        .collect::<Vec<_>>();
    applications.extend(
        dock_items
            .iter()
            .filter(|item| item.is_pinned)
            .filter(|item| {
                snapshot
                    .application_index_for_key(&item.application_key)
                    .is_none()
            })
            .map(|item| SettingsApplicationRecord::from_dock(item, settings)),
    );

    applications.sort_by_cached_key(|application| {
        (!application.customized, application.name.to_lowercase())
    });
    applications
}

pub(super) fn hydrate_previews(
    runtime: &mut SettingsRuntime,
    snapshot: &ApplicationCatalogSnapshot,
    dock_items: &[DockItem],
) {
    let ids = visible_application_ids(runtime);
    runtime.expected_icons.clear();
    runtime.hydrated_icons.retain(|id, _| ids.contains(id));
    let _ = runtime.scene.retain_application_icons(&ids);
    if ids.is_empty() {
        runtime.icon_hydrator.request_settings(Vec::new());
        return;
    }

    let settings = runtime.scene.draft().clone();
    let mut requests = Vec::new();
    for id in ids {
        let Some((identity, icon_source)) =
            application_icon_source(snapshot, dock_items, &id)
        else {
            continue;
        };
        let custom_image_path = settings
            .application_icon_override_for(&identity)
            .map(|override_| override_.image_path.clone().into());
        let request = SettingsIconRequest {
            target: SettingsIconTarget::Native,
            identity: id,
            icon_source: icon_source.into(),
            custom_image_path,
            pixel_size: PREVIEW_ICON_PIXEL_SIZE,
            settings_revision: runtime.icon_settings_revision,
        };
        runtime
            .expected_icons
            .insert(request.identity.clone(), request.clone());
        if let Some(icon) = runtime
            .hydrated_icons
            .get(&request.identity)
            .filter(|icon| {
                icon.icon_source == request.icon_source
                    && icon.custom_image_path == request.custom_image_path
                    && icon.pixel_size == request.pixel_size
                    && icon.settings_revision == request.settings_revision
            })
            .and_then(|icon| icon.icon.clone())
        {
            let _ = runtime.scene.set_application_icon(&request.identity, icon);
        } else {
            requests.push(request);
        }
    }
    runtime.icon_hydrator.request_settings(requests);
}

pub(super) fn application_icon_source<'a>(
    catalog: &'a ApplicationCatalogSnapshot,
    items: &'a [DockItem],
    id: &str,
) -> Option<(ApplicationIdentity, &'a str)> {
    catalog
        .applications
        .iter()
        .find(|application| application.id.eq_ignore_ascii_case(id))
        .map(|application| {
            (
                application.application_identity(),
                application.icon_source.as_str(),
            )
        })
        .or_else(|| {
            items
                .iter()
                .find(|item| item.id.eq_ignore_ascii_case(id))
                .map(|item| (item.application_identity(), item.icon_source.as_str()))
        })
}

fn visible_application_ids(runtime: &SettingsRuntime) -> Vec<String> {
    if !runtime.is_visible() {
        return Vec::new();
    }
    let started = Instant::now();
    let ids = runtime.scene.application_preview_ids();
    METRICS.record_layout(LayoutOperation::SettingsVisibleRows, started.elapsed());
    ids
}
