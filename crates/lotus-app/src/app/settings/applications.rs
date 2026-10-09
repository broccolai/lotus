use std::time::Instant;

use lotus_core::dock::DockItem;
use lotus_core::settings::DockSettings;
use lotus_settings::scene::{SettingsApplicationRecord, SettingsControl};
use lotus_windows::icon_hydrator::SettingsIconRequest;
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
    if ids.is_empty() {
        return;
    }

    let settings = runtime.scene.draft().clone();
    let mut requests = Vec::new();
    for id in ids {
        let source = snapshot
            .applications
            .iter()
            .find(|application| application.id.eq_ignore_ascii_case(&id))
            .map(|application| {
                (
                    application.application_identity(),
                    application.icon_source.as_str(),
                )
            })
            .or_else(|| {
                dock_items
                    .iter()
                    .find(|item| item.id.eq_ignore_ascii_case(&id))
                    .map(|item| (item.application_identity(), item.icon_source.as_str()))
            });
        let Some((identity, icon_source)) = source else {
            continue;
        };
        let custom_image_path = settings
            .application_icon_override_for(&identity)
            .map(|override_| override_.image_path.clone().into());
        let request = SettingsIconRequest {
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

fn visible_application_ids(runtime: &SettingsRuntime) -> Vec<String> {
    let started = Instant::now();
    let layout = runtime.scene.layout();
    METRICS.record_layout(LayoutOperation::SettingsVisibleRows, started.elapsed());
    let mut ids = layout
        .controls
        .iter()
        .filter(|entry| layout.content_intersects_viewport(entry.bounds))
        .filter_map(|entry| match entry.control {
            SettingsControl::ApplicationRow(index) => {
                runtime.scene.applications().get(index)
            }
            _ => None,
        })
        .map(|application| application.id.clone())
        .collect::<Vec<_>>();

    if let Some(selected) = runtime.scene.selected_application()
        && !ids.iter().any(|id| id.eq_ignore_ascii_case(&selected.id))
    {
        ids.push(selected.id.clone());
    }

    ids
}
