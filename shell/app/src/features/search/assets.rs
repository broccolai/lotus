use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use lotus_core::application::ApplicationEntry;
use lotus_core::settings::DockSettings;
use lotus_ui::icon::RasterIcon;
use lotus_windows::assets::icon_hydrator::{
    HydratedLauncherIcon, LauncherIconClient, LauncherIconRequest,
};

use super::{DockIcon, LauncherScene};

const MAX_HYDRATED_ICONS: usize = 64;

pub(super) struct LauncherAssets {
    hydrator: LauncherIconClient,
    retained: BTreeMap<LauncherIconKey, RasterIcon>,
    visible: Vec<LauncherIconKey>,
    generation: u64,
    settings_revision: u64,
}

impl LauncherAssets {
    pub(super) fn new(hydrator: LauncherIconClient) -> Self {
        Self {
            hydrator,
            retained: BTreeMap::new(),
            visible: Vec::new(),
            generation: 0,
            settings_revision: 0,
        }
    }

    pub(super) fn reset(&mut self) {
        self.settings_revision = self.settings_revision.wrapping_add(1);
        self.retained.clear();
        self.cancel();
    }

    fn cancel(&mut self) {
        if !self.visible.is_empty() {
            self.generation = self.generation.wrapping_add(1);
            self.visible.clear();
            self.hydrator.request_launcher(Vec::new());
        }
    }

    pub(super) fn bind<'a>(
        &mut self,
        scene: &mut LauncherScene,
        entries: impl Iterator<Item = &'a ApplicationEntry> + Clone,
        settings: &DockSettings,
    ) {
        if scene.is_command_mode() || scene.is_calculator_mode() {
            self.cancel();
            return;
        }

        let size = scene.result_icon_size().get();
        let keys = entries
            .clone()
            .map(|entry| LauncherIconKey::from_entry(entry, size, self.settings_revision))
            .collect::<Vec<_>>();
        for (index, key) in keys.iter().enumerate() {
            if let Some(icon) = self.retained.get(key) {
                scene.set_application_icon(index, DockIcon::Raster(icon.clone()));
            }
        }
        if keys == self.visible {
            return;
        }

        self.visible = keys;
        self.generation = self.generation.wrapping_add(1);
        let mut requested = BTreeSet::new();
        let requests = entries
            .zip(&self.visible)
            .filter(|(_, key)| !self.retained.contains_key(*key) && requested.insert(*key))
            .map(|(entry, key)| LauncherIconRequest {
                generation: self.generation,
                identity: key.identity.clone(),
                icon_source: entry.icon_source.clone().into(),
                custom_image_path:
                    crate::applications::icon_override::application_icon_path(
                        settings,
                        entry.app_user_model_id.as_deref(),
                        Some(&entry.launch_target),
                        Path::new(&entry.icon_source),
                    ),
                pixel_size: size,
                settings_revision: self.settings_revision,
            })
            .collect();
        self.hydrator.request_launcher(requests);
    }

    pub(super) fn drain(
        &mut self,
        scene: &mut LauncherScene,
        results: impl IntoIterator<Item = HydratedLauncherIcon>,
    ) -> bool {
        let mut changed = false;
        for result in results {
            if result.generation != self.generation
                || result.settings_revision != self.settings_revision
            {
                continue;
            }
            let Some(icon) = result.icon else {
                continue;
            };
            let key = LauncherIconKey {
                identity: result.identity,
                pixel_size: result.pixel_size,
                settings_revision: result.settings_revision,
            };
            if self.retained.get(&key) == Some(&icon) {
                continue;
            }

            // One source can supply several launch targets with different arguments.
            let mut matched = false;
            for (index, visible) in self.visible.iter().enumerate() {
                if *visible == key {
                    scene.set_application_icon(index, DockIcon::Raster(icon.clone()));
                    matched = true;
                }
            }
            if matched {
                self.retained.insert(key, icon);
                changed = true;
            }
        }
        while self.retained.len() > MAX_HYDRATED_ICONS {
            if let Some(key) = self
                .retained
                .keys()
                .find(|key| !self.visible.contains(key))
                .cloned()
            {
                self.retained.remove(&key);
            } else {
                self.retained.pop_first();
            }
        }
        changed
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct LauncherIconKey {
    identity: String,
    pixel_size: u32,
    settings_revision: u64,
}

impl LauncherIconKey {
    fn from_entry(
        entry: &ApplicationEntry,
        pixel_size: u32,
        settings_revision: u64,
    ) -> Self {
        Self {
            identity: format!(
                "{}\u{1f}{}\u{1f}{}",
                entry.app_user_model_id.as_deref().unwrap_or_default(),
                entry.launch_target,
                entry.icon_source,
            ),
            pixel_size,
            settings_revision,
        }
    }
}
