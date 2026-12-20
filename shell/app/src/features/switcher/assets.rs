use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use lotus_core::application::ApplicationPresentationIcon;
use lotus_core::window::{TrackedWindowKey, WindowInfo};
use lotus_ui::icon::RasterIcon;
use lotus_windows::assets::icon_hydrator::{
    HydratedSwitcherIcon, SwitcherIconClient, SwitcherIconRequest,
};

use super::entries::EntrySources;
use crate::presentation::visuals::{DockIcon, SwitcherItem, SwitcherScene};

const MAX_RETAINED_SWITCHER_ICONS: usize = 128;

#[derive(Clone)]
struct RetainedSwitcherIcon {
    pixel_size: u32,
    settings_revision: u64,
    presentation_icon: Option<ApplicationPresentationIcon>,
    custom_image_path: Option<PathBuf>,
    icon: RasterIcon,
}

pub(super) struct SwitcherAssets {
    hydrator: SwitcherIconClient,
    sources: Vec<SwitcherIconRequest>,
    generation: u64,
    requested: Option<(std::ops::Range<usize>, u32)>,
    pending: BTreeSet<TrackedWindowKey>,
    settings_revision: u64,
    retained: BTreeMap<TrackedWindowKey, RetainedSwitcherIcon>,
}

impl SwitcherAssets {
    pub(super) fn new(hydrator: SwitcherIconClient) -> Self {
        Self {
            hydrator,
            sources: Vec::new(),
            generation: 0,
            requested: None,
            pending: BTreeSet::new(),
            settings_revision: 0,
            retained: BTreeMap::new(),
        }
    }

    pub(super) fn reset(&mut self) {
        self.settings_revision = self.settings_revision.wrapping_add(1);
        self.retained.clear();
    }

    fn next_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.requested = None;
        self.pending.clear();
    }

    pub(super) fn cancel(&mut self) {
        self.next_generation();
        self.hydrator.request_switcher(Vec::new());
    }

    pub(super) fn retain_live_windows(&mut self, windows: &BTreeSet<TrackedWindowKey>) {
        self.retained.retain(|window, _| windows.contains(window));
        self.pending.retain(|window| windows.contains(window));
    }

    pub(super) fn bind(
        &mut self,
        windows: &[WindowInfo],
        pixel_size: u32,
        sources: &EntrySources<'_>,
    ) -> Vec<SwitcherItem> {
        self.next_generation();
        self.sources.clear();
        windows
            .iter()
            .map(|window| {
                let entry = sources.resolve(window);
                let request = SwitcherIconRequest {
                    generation: self.generation,
                    window: window.key(),
                    executable_path: window.executable_path.clone(),
                    presentation_icon: entry.presentation_icon,
                    custom_image_path: entry.custom_image_path,
                    pixel_size,
                    settings_revision: self.settings_revision,
                };
                let icon = self
                    .retained
                    .get(&request.window)
                    .filter(|icon| icon.matches(&request))
                    .map(|icon| DockIcon::Raster(icon.icon.clone()));
                self.sources.push(request);
                SwitcherItem {
                    key: window.key(),
                    title: entry.title,
                    icon,
                }
            })
            .collect()
    }

    pub(super) fn unbind(&mut self) {
        // Normal dismissal still allows outstanding work to warm the next session.
        self.sources.clear();
    }

    pub(super) fn request_visible(&mut self, scene: &SwitcherScene) {
        let pixel_size = super::sampled_icon_size(scene.dpi());
        let range = scene.visible_range_with_margin(2);
        // Replacing the queue cancels work in flight, even for identical requests.
        if self
            .requested
            .as_ref()
            .is_some_and(|(previous, size)| *previous == range && *size == pixel_size)
        {
            return;
        }
        self.requested = Some((range.clone(), pixel_size));
        let requests: Vec<_> = self.sources[range]
            .iter()
            .filter(|request| {
                !self
                    .retained
                    .get(&request.window)
                    .is_some_and(|icon| icon.matches(request))
            })
            .cloned()
            .collect();
        self.pending = requests.iter().map(|request| request.window).collect();
        self.hydrator.request_switcher(requests);
    }

    pub(super) fn drain(
        &mut self,
        results: impl IntoIterator<Item = HydratedSwitcherIcon>,
        scene: &mut Option<SwitcherScene>,
    ) -> bool {
        let mut changed = false;
        for result in results {
            if result.settings_revision != self.settings_revision
                || result.generation != self.generation
                || self
                    .requested
                    .as_ref()
                    .is_none_or(|(_, size)| *size != result.pixel_size)
                || !self.pending.remove(&result.window)
            {
                continue;
            }
            let Some(icon) = result.icon else {
                continue;
            };
            self.retained.insert(
                result.window,
                RetainedSwitcherIcon {
                    pixel_size: result.pixel_size,
                    settings_revision: result.settings_revision,
                    presentation_icon: result.presentation_icon,
                    custom_image_path: result.custom_image_path,
                    icon: icon.clone(),
                },
            );
            if self.retained.len() > MAX_RETAINED_SWITCHER_ICONS {
                let _ = self.retained.pop_first();
            }
            if let Some(scene) = scene
                && super::sampled_icon_size(scene.dpi()) == result.pixel_size
            {
                changed |= scene.set_icon(result.window, Some(DockIcon::Raster(icon)));
            }
        }
        changed
    }
}

impl RetainedSwitcherIcon {
    fn matches(&self, request: &SwitcherIconRequest) -> bool {
        self.pixel_size == request.pixel_size
            && self.settings_revision == request.settings_revision
            && self.presentation_icon == request.presentation_icon
            && self.custom_image_path == request.custom_image_path
    }
}
