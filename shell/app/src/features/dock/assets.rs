use std::collections::HashMap;

use lotus_core::application::ApplicationCatalogSnapshot;
use lotus_core::dock::DockItem;
use lotus_core::settings::DockSettings;
use lotus_media::MediaSnapshot;
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_ui::icon::RasterIcon;
use lotus_windows::assets::icon_hydrator::{
    DockIconClient, DockIconRequest, HydratedDockIcon,
};

use crate::presentation::visuals::DockIcon;

#[derive(Default)]
pub(super) struct DockAssets {
    icon_hydrator: Option<DockIconClient>,
    hydrated_icons: HashMap<String, HydratedDockIcon>,
}

impl DockAssets {
    pub(super) fn media_artwork(
        &self,
        settings: &DockSettings,
        snapshot: &MediaSnapshot,
        items: &[DockItem],
        catalog: &ApplicationCatalogSnapshot,
        pixel_size: u32,
    ) -> Option<DockIcon> {
        if let Some(artwork) = snapshot.artwork.clone() {
            return Some(DockIcon::Raster(artwork));
        }

        let source = catalog.key_for_external_identifier(&snapshot.source_id)?;
        let item = items.iter().find(|item| item.application_key == source)?;
        self.hydrated_icon(item, settings, pixel_size)
            .map(DockIcon::Raster)
    }

    pub(super) fn prepare_icons(
        &self,
        items: &[DockItem],
        settings: &DockSettings,
        pixel_size: u32,
    ) -> Vec<Option<DockIcon>> {
        items
            .iter()
            .map(|item| {
                let result = self.current_icon(item, settings, pixel_size)?;
                Some(
                    result
                        .icon
                        .clone()
                        .map_or(DockIcon::Embedded(EmbeddedIcon::Open), DockIcon::Raster),
                )
            })
            .collect()
    }

    pub(super) fn hydrated_icon(
        &self,
        item: &DockItem,
        settings: &DockSettings,
        pixel_size: u32,
    ) -> Option<RasterIcon> {
        self.current_icon(item, settings, pixel_size)?.icon.clone()
    }

    fn current_icon(
        &self,
        item: &DockItem,
        settings: &DockSettings,
        pixel_size: u32,
    ) -> Option<&HydratedDockIcon> {
        self.hydrated_icons
            .get(&item.id)
            .filter(|icon| same_subject(item, settings, &icon.request, pixel_size))
    }

    pub(super) fn drain(
        &mut self,
        items: &[DockItem],
        settings: &DockSettings,
        pixel_size: u32,
        results: impl IntoIterator<Item = HydratedDockIcon>,
    ) -> bool {
        let mut changed = false;
        for result in results {
            let id = &result.request.identity;
            if self.hydrated_icons.get(id) == Some(&result) {
                continue;
            }
            if items
                .iter()
                .any(|item| same_subject(item, settings, &result.request, pixel_size))
            {
                self.hydrated_icons.insert(id.clone(), result);
                changed = true;
            }
        }
        changed
    }

    pub(super) fn retain(
        &mut self,
        items: &[DockItem],
        settings: &DockSettings,
        pixel_size: u32,
    ) {
        self.hydrated_icons.retain(|_, icon| {
            items
                .iter()
                .any(|item| same_subject(item, settings, &icon.request, pixel_size))
        });
    }

    pub(super) fn request(
        &self,
        items: &[DockItem],
        settings: &DockSettings,
        pixel_size: u32,
    ) {
        let requests = items
            .iter()
            .filter_map(|item| {
                let missing = self.current_icon(item, settings, pixel_size).is_none();
                missing.then(|| DockIconRequest {
                    application_key: item.application_key.clone(),
                    identity: item.id.clone(),
                    window: icon_window(item),
                    executable_path: item.executable_path.clone().into(),
                    presentation_icon: item.presentation_icon.clone(),
                    custom_image_path:
                        crate::applications::icon_override::application_icon_path_for_identity(
                            settings,
                            &item.application_identity(),
                        ),
                    pixel_size,
                })
            })
            .collect();
        if let Some(client) = &self.icon_hydrator {
            client.request_dock(requests);
        }
    }

    pub(super) fn attach(&mut self, client: DockIconClient) {
        self.icon_hydrator = Some(client);
    }
}

fn icon_window(item: &DockItem) -> Option<lotus_core::window::TrackedWindowKey> {
    item.windows
        .first()
        .map(lotus_core::window::WindowInfo::key)
}

fn same_subject(
    item: &DockItem,
    settings: &DockSettings,
    icon: &DockIconRequest,
    pixel_size: u32,
) -> bool {
    icon.identity == item.id
        && icon.application_key == item.application_key
        && icon.window == icon_window(item)
        && icon.executable_path == item.executable_path
        && icon.presentation_icon == item.presentation_icon
        && icon.custom_image_path
            == crate::applications::icon_override::application_icon_path_for_identity(
                settings,
                &item.application_identity(),
            )
        && icon.pixel_size == pixel_size
}

#[cfg(test)]
mod tests {
    use lotus_core::application::WindowApplicationAssignments;
    use lotus_core::settings::PinnedApp;
    use lotus_core::window::{TrackedWindowKey, WindowId};

    use super::*;

    #[test]
    fn a_late_window_icon_cannot_replace_a_current_pin_icon() {
        let settings = DockSettings {
            pinned_apps: vec![PinnedApp {
                id: "pin".into(),
                name: "Pin".into(),
                launch_target: r"C:\Apps\pin.exe".into(),
                ..PinnedApp::default()
            }],
            ..DockSettings::default()
        };
        let items = lotus_dock::model::DockModel::default().project_snapshot(
            &settings,
            &[],
            &WindowApplicationAssignments::default(),
            &[],
            &[],
        );
        let pin = &items[0];
        let current = HydratedDockIcon {
            request: DockIconRequest {
                application_key: pin.application_key.clone(),
                identity: pin.id.clone(),
                window: None,
                executable_path: pin.executable_path.clone().into(),
                presentation_icon: pin.presentation_icon.clone(),
                custom_image_path: None,
                pixel_size: 1,
            },
            icon: Some(RasterIcon::new("pin".into(), 1, 1, vec![0; 4]).unwrap()),
        };
        let mut stale = current.clone();
        stale.request.window = Some(TrackedWindowKey {
            id: WindowId::new(1),
            process_id: 2,
            incarnation: 3,
        });
        let mut assets = DockAssets::default();
        let mut missing = current.clone();
        missing.icon = None;
        assert!(assets.drain(&items, &settings, 1, [missing]));
        assert!(matches!(
            assets.prepare_icons(&items, &settings, 1)[0],
            Some(DockIcon::Embedded(_))
        ));
        assert!(assets.drain(&items, &settings, 1, [current.clone()]));
        assert!(!assets.drain(&items, &settings, 1, [stale]));
        assert_eq!(assets.hydrated_icon(pin, &settings, 1), current.icon);
        assets.retain(&items, &settings, 2);
        assert!(assets.hydrated_icons.is_empty());
    }
}
