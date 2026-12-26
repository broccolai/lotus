mod assets;
pub(crate) mod auto_hide;
mod cycle;
mod display_indicator;
pub(crate) mod events;
mod interaction;
mod mascot;
mod pinning;
pub(crate) mod pointer;
pub(crate) mod preview;
pub(crate) mod primary;
mod projection;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use assets::DockAssets;
use lotus_core::dock::DockItem;
use lotus_core::settings::{DockSettings, SettingsChanges};
use lotus_core::window::{TrackedWindowKey, WindowInfo};
use lotus_dock::interaction::DockInteraction;
use lotus_dock::model::{DockModel, DockReorder, DockReorderRequest};
use lotus_media::{MediaSessionId, MediaSnapshot};
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_windows::WindowHandle;
use lotus_windows::assets::icon_hydrator::{DockIconClient, HydratedDockIcon};
use lotus_windows::diagnostics::responsiveness::METRICS;
use mascot::Mascot;
pub(crate) use projection::{dock_anchor, metrics};

use crate::applications::ApplicationView;
use crate::error::AppError;
use crate::features::status::items::docked_status_items;
use crate::presentation::theme::theme_for;
use crate::presentation::visuals::{
    DockIcon, DockItem as SceneDockItem, DockMetrics, DockScene, MediaItem,
};

const NATIVE_ICON_SAMPLE_SCALE: u32 = 2;

pub(crate) struct DockRuntime {
    status_owner: WindowHandle,
    settings: Rc<DockSettings>,
    model: DockModel,
    scene: DockScene,
    assets: DockAssets,
    interaction: DockInteraction,
    media: Option<MediaItem>,
    activity: HashMap<TrackedWindowKey, lotus_dock::activity::Activity>,
    cycle: cycle::WindowCycle,
    recent_windows: HashMap<String, Vec<TrackedWindowKey>>,
    revision: u64,
    interaction_revision: u64,
    mascot: Mascot,
    applications: Arc<ApplicationView>,
}

impl DockRuntime {
    pub(crate) fn new(
        status_owner: WindowHandle,
        settings: Rc<DockSettings>,
        windows: &[WindowInfo],
        applications: Arc<ApplicationView>,
        dpi: u32,
        drag_threshold: (u32, u32),
    ) -> Result<Self, AppError> {
        let metrics = metrics(&settings)?;
        let mut scene = Self::configured_scene(dpi, &settings, metrics)
            .ok_or(AppError::InvalidScene)?;
        scene.replace_status_items(docked_status_items(&settings, status_owner));
        let mut runtime = Self {
            status_owner,
            settings,
            model: DockModel::default(),
            scene,
            assets: DockAssets::default(),
            interaction: DockInteraction::new(drag_threshold),
            media: None,
            activity: HashMap::new(),
            cycle: cycle::WindowCycle::default(),
            recent_windows: HashMap::new(),
            revision: 0,
            interaction_revision: 0,
            mascot: Mascot::default(),
            applications,
        };
        runtime.model.rebuild(runtime.projected_items(windows));
        runtime.reset_mascot_animation();
        runtime.refresh_scene_items();
        Ok(runtime)
    }

    fn configured_scene(
        dpi: u32,
        settings: &DockSettings,
        metrics: DockMetrics,
    ) -> Option<DockScene> {
        let mut scene = DockScene::new(
            dpi,
            metrics,
            DockIcon::Embedded(EmbeddedIcon::LotusPixel),
            Vec::new(),
        )?;
        scene.set_reduced_motion(lotus_windows::window::reduced_motion());
        scene.set_anchor(dock_anchor(settings.dock_zone));
        scene.set_launcher_button_visible(settings.show_app_dock);
        let _ = scene.set_theme(theme_for(settings));
        scene.set_show_desktop_button(settings.show_desktop_button);
        Some(scene)
    }

    pub(crate) fn refresh_titles(&mut self, windows: &[WindowInfo]) {
        self.model.refresh_titles(windows);
    }

    pub(crate) fn rebuild(
        &mut self,
        windows: &[WindowInfo],
        applications: Arc<ApplicationView>,
    ) {
        self.applications = applications;
        let items = self.projected_items(windows);
        if self
            .interaction
            .reconcile_sources(&mut self.scene, self.model.items(), &items)
        {
            self.interaction_revision = self.interaction_revision.wrapping_add(1);
        }
        self.model.rebuild(items);
        self.retain_current_window_icons();
        let final_items = self.project_visible_items();
        self.scene.transition_items(final_items, Instant::now());
        self.mark_primary_display();
        self.mark_changed();
        self.request_native_window_icons();
    }

    fn registered_application_for_item(
        &self,
        item: &DockItem,
    ) -> Option<lotus_core::application::RegisteredApplication> {
        self.applications
            .catalog()
            .application_for_key(&item.application_key)
            .cloned()
    }

    fn projected_items(&self, windows: &[WindowInfo]) -> Vec<DockItem> {
        let settings = &self.settings;
        let started = Instant::now();
        let items = self.model.project_snapshot(
            settings,
            windows,
            self.applications.assignments(),
            &self.applications.catalog().applications,
            self.applications.pinned_assignments(),
        );
        METRICS.record_dock_projection(started.elapsed());
        items
    }

    pub(crate) fn set_dpi(&mut self, dpi: u32) -> Result<(), AppError> {
        if dpi == self.scene.dpi() {
            return Ok(());
        }
        self.scene
            .set_dpi(dpi)
            .then_some(())
            .ok_or(AppError::InvalidScene)?;
        self.invalidate_interaction();
        self.refresh_scene_items();
        Ok(())
    }

    pub(crate) fn set_drag_threshold(&mut self, threshold: (u32, u32)) {
        self.interaction.set_drag_threshold(threshold);
    }

    // A task update changes pixels only. Keep it off the icon hydration,
    // geometry, replica reconstruction and input revision paths.
    pub(crate) fn update_activity(
        &mut self,
        activity: HashMap<TrackedWindowKey, lotus_dock::activity::Activity>,
        monitors: &mut crate::presentation::monitors::MonitorDocks,
    ) -> bool {
        if activity == self.activity {
            return false;
        }
        self.activity = activity;
        let items = self.model.items();
        let group = |index: usize| {
            items.get(index).map_or_else(Default::default, |item| {
                projection::group_activity(
                    item,
                    &self.activity,
                    self.settings.show_app_badges,
                )
            })
        };
        self.scene.update_activity(group);
        monitors.update_activity(self.revision, &group);
        true
    }

    pub(crate) fn refresh_scene_items(&mut self) {
        self.retain_current_window_icons();
        let scene_items = self.project_visible_items();
        if self.settings.show_app_dock && self.scene.has_departures() {
            self.scene.transition_items(scene_items, Instant::now());
        } else {
            self.scene.replace_items(scene_items);
        }
        self.mark_primary_display();
        self.mark_changed();
        self.request_native_window_icons();
    }

    fn mark_primary_display(&mut self) {
        if self.settings.show_other_display_indicators
            && self.settings.show_running_indicators
        {
            Self::mark_display(&mut self.scene, self.model.items(), Some((0, 0)));
        }
    }

    fn mark_display(scene: &mut DockScene, items: &[DockItem], origin: Option<(i32, i32)>) {
        scene.mark_other_displays(|index| {
            items.get(index).is_some_and(|item| {
                display_indicator::only_on_other_displays(item, |window| {
                    Some(window.display_origin? == origin?)
                })
            })
        });
    }

    fn project_visible_items(&mut self) -> Vec<SceneDockItem> {
        self.scene
            .set_reduced_motion(lotus_windows::window::reduced_motion());
        let items = self.scene_items();
        // Hydration can insert or remove a hit target without changing the model.
        let previous = self.scene.items().iter().filter(|item| !item.is_exiting());
        if previous
            .map(SceneDockItem::source_index)
            .ne(items.iter().map(SceneDockItem::source_index))
        {
            self.invalidate_interaction();
        }
        items
    }

    fn scene_items(&self) -> Vec<SceneDockItem> {
        let pixel_size = self
            .scene
            .icon_size_pixels()
            .saturating_mul(NATIVE_ICON_SAMPLE_SCALE);
        if !self.settings.show_app_dock {
            return Vec::new();
        }
        let icons =
            self.assets
                .prepare_icons(self.model.items(), &self.settings, pixel_size);
        projection::scene_items(self.model.items(), &icons, &self.settings, &self.activity)
    }

    pub(crate) fn advance_departure(&mut self, now: Instant) -> bool {
        if !self
            .scene
            .set_reduced_motion(lotus_windows::window::reduced_motion())
            && !self.scene.advance_departure(now)
        {
            return false;
        }
        // Closing a gap changes hit targets even though source indices are stable.
        self.invalidate_interaction();
        self.mark_changed();
        true
    }

    pub(crate) fn hover_groups(&self) -> Vec<Vec<TrackedWindowKey>> {
        self.items()
            .iter()
            .map(|item| {
                lotus_dock::popup::order_picker_keys(
                    &item.windows,
                    None,
                    self.recent_windows.get(&item.id).map_or(&[], Vec::as_slice),
                )
            })
            .collect()
    }

    pub(crate) fn button_slots(
        &self,
        scene: &DockScene,
    ) -> Vec<(TrackedWindowKey, lotus_dock::scene::PixelRect)> {
        let size = scene.desired_size();
        let mut slots = Vec::new();
        for item in scene.layout(size.width(), size.height()).items {
            if item.exiting {
                continue;
            }
            let Some(app) = self.items().get(item.source_index) else {
                continue;
            };
            let start = slots.len();
            slots.extend(app.windows.iter().map(|window| (window.key(), item.bounds)));
            if let Some(recent) = self.recent_windows.get(&app.id) {
                slots[start..].sort_by_key(|(key, _)| {
                    recent.iter().position(|k| k == key).unwrap_or(usize::MAX)
                });
            }
        }
        slots
    }

    pub(crate) fn mark_replica_display(&self, scene: &mut DockScene, owner: WindowHandle) {
        if self.settings.show_other_display_indicators
            && self.settings.show_running_indicators
        {
            Self::mark_display(scene, self.model.items(), owner.display_origin());
        }
    }

    /// Share model order and artwork, never the primary window's pointer state.
    pub(crate) fn replica_scene(
        &self,
        owner: WindowHandle,
        dpi: u32,
    ) -> Result<DockScene, AppError> {
        if dpi == 0 {
            return Err(AppError::InvalidScene);
        }
        let mut scene = self.scene.clone();
        // Hydration samples the primary scene once. Scale that artwork with
        // the replica layout instead of looking up an unrequested pixel size.
        scene.set_dpi(dpi);
        scene.set_hovered(None);
        scene.set_pressed(None);
        scene.cancel_drag();
        scene.replace_status_items(docked_status_items(&self.settings, owner));
        Ok(scene)
    }

    pub(crate) const fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) const fn interaction_revision(&self) -> u64 {
        self.interaction_revision
    }

    pub(crate) fn invalidate_interaction(&mut self) {
        self.cancel_pointer();
        self.interaction_revision = self.interaction_revision.wrapping_add(1);
    }

    fn mark_changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn settings(&self) -> &DockSettings {
        &self.settings
    }

    pub(crate) fn items(&self) -> &[DockItem] {
        self.model.items()
    }

    pub(crate) fn prepare_reorder(
        &self,
        request: &DockReorderRequest,
    ) -> Option<DockReorder> {
        self.model
            .prepare_reorder(&self.settings.item_order, request)
    }

    pub(crate) fn preview_reorder(&mut self, reorder: DockReorder) {
        self.model.preview_reorder(reorder);
        self.invalidate_interaction();
        self.refresh_scene_items();
    }

    pub(crate) fn confirm_reorder(&mut self, settings: Rc<DockSettings>) {
        // The scene already has the right order. Keep icons, hover, and any
        // windows that appeared during the write instead of rebuilding them.
        self.settings = settings;
        self.model.finish_reorder();
    }

    pub(crate) fn rollback_reorder(&mut self, windows: &[WindowInfo]) {
        self.model.finish_reorder();
        self.rebuild(windows, self.applications.clone());
    }

    pub(crate) const fn scene(&self) -> &DockScene {
        &self.scene
    }

    pub(crate) fn apply_settings(
        &mut self,
        settings: Rc<DockSettings>,
        changes: SettingsChanges,
        windows: &[WindowInfo],
        applications: Arc<ApplicationView>,
    ) -> Result<(), AppError> {
        // Even a nonvisual change must survive the next pin or reorder.
        self.settings = settings;
        if changes.items {
            self.applications = applications;
            self.model.rebuild(self.projected_items(windows));
        }
        if changes.scene {
            self.reconfigure_scene()?;
        }
        if changes.scene || changes.items {
            self.invalidate_interaction();
        }
        if changes.scene || changes.items || changes.icons {
            self.refresh_scene_items();
        }
        if changes.mascot {
            self.reset_mascot_animation();
            self.mark_changed();
        }
        Ok(())
    }

    fn reconfigure_scene(&mut self) -> Result<(), AppError> {
        let settings = &self.settings;
        let mut scene =
            Self::configured_scene(self.scene.dpi(), settings, metrics(settings)?)
                .ok_or(AppError::InvalidScene)?;
        scene.set_mascot(self.mascot.icon());
        if let Some(media) = &mut self.media {
            media.show_metadata = settings.show_media_metadata;
        }
        if settings.show_media_controls && settings.media_zone == settings.dock_zone {
            scene.replace_media(self.media.clone());
        }
        scene.replace_status_items(docked_status_items(settings, self.status_owner));
        self.scene = scene;
        Ok(())
    }

    pub(crate) fn refresh_status(&mut self) -> bool {
        let next = docked_status_items(&self.settings, self.status_owner);
        if self.scene.status_items() == next {
            return false;
        }
        if self.scene.replace_status_items(next) {
            self.invalidate_interaction();
        }
        self.mark_changed();
        true
    }

    pub(crate) fn advanced_color_changed(&mut self) {
        let _ = self.refresh_status();
        self.mark_changed();
    }

    pub(crate) fn replace_media(
        &mut self,
        observed: Option<(&MediaSnapshot, MediaSessionId)>,
    ) -> bool {
        let media = observed.map(|(snapshot, session)| self.media_item(snapshot, session));
        if self.media == media {
            return false;
        }
        let settings = &self.settings;
        if !settings.show_media_controls || settings.media_zone != settings.dock_zone {
            // An external strip owns its own hit targets. Playback there must
            // not cancel a drag on the app dock or rebuild every replica.
            self.media = media;
            return true;
        }
        let action_changed = match (&self.media, &media) {
            (Some(previous), Some(current)) => {
                previous.session != current.session
                    || previous.source_id != current.source_id
                    || previous.controls != current.controls
                    || previous.playback != current.playback
            }
            (None, None) => false,
            _ => true,
        };
        if self.media.is_some() != media.is_some() {
            // Adding or removing the strip moves hit targets under the pointer.
            self.invalidate_interaction();
        } else if action_changed {
            // Reject queued replica actions. The primary scene reconciles its
            // own held media button without disturbing an unrelated icon drag.
            self.interaction_revision = self.interaction_revision.wrapping_add(1);
        }
        self.media = media;
        self.scene.replace_media(self.media.clone());
        self.mark_changed();
        true
    }

    pub(crate) fn media(&self) -> Option<&MediaItem> {
        self.media.as_ref()
    }

    pub(crate) fn mascot_animation_deadline(&mut self, visible: bool) -> Option<Instant> {
        self.mascot
            .deadline(visible && self.settings.show_app_dock, Instant::now())
    }

    pub(crate) fn advance_mascot_animation(&mut self) -> bool {
        let Some(icon) = self.mascot.next_frame(Instant::now()) else {
            return false;
        };
        self.scene.set_mascot(DockIcon::Raster(icon));
        self.mark_changed();
        true
    }

    fn reset_mascot_animation(&mut self) {
        self.mascot = Mascot::load(self.settings.mascot_image_path.as_deref());
        self.scene.set_mascot(self.mascot.icon());
    }

    fn media_item(&self, snapshot: &MediaSnapshot, session: MediaSessionId) -> MediaItem {
        let artwork = self
            .assets
            .media_artwork(
                &self.settings,
                snapshot,
                self.model.items(),
                self.applications.catalog(),
                self.scene
                    .icon_size_pixels()
                    .saturating_mul(NATIVE_ICON_SAMPLE_SCALE),
            )
            .unwrap_or(DockIcon::Embedded(EmbeddedIcon::Music));
        projection::media_item(
            snapshot,
            session,
            artwork,
            self.settings.show_media_metadata,
        )
    }

    pub(crate) fn drain_hydrated_window_icons(
        &mut self,
        results: impl IntoIterator<Item = HydratedDockIcon>,
    ) -> bool {
        let icon_size = self
            .scene
            .icon_size_pixels()
            .saturating_mul(NATIVE_ICON_SAMPLE_SCALE);
        let changed =
            self.assets
                .drain(self.model.items(), &self.settings, icon_size, results);
        if changed {
            self.refresh_scene_items();
        }
        changed
    }

    fn request_native_window_icons(&self) {
        let pixel_size = self
            .scene
            .icon_size_pixels()
            .saturating_mul(NATIVE_ICON_SAMPLE_SCALE);
        self.assets
            .request(self.model.items(), &self.settings, pixel_size);
    }

    fn retain_current_window_icons(&mut self) {
        let pixel_size = self
            .scene
            .icon_size_pixels()
            .saturating_mul(NATIVE_ICON_SAMPLE_SCALE);
        self.assets
            .retain(self.model.items(), &self.settings, pixel_size);
    }

    pub(crate) fn attach_icon_hydrator(&mut self, icon_hydrator: DockIconClient) {
        self.assets.attach(icon_hydrator);
        self.request_native_window_icons();
    }
}
