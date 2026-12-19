mod assets;
mod interaction;
mod mascot;
mod pinning;
pub(super) mod pointer;
pub(super) mod preview;
mod projection;
mod status_observation;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use assets::DockAssets;
use lotus_core::application::{ApplicationKey, PinnedApplicationAssignment};
use lotus_core::dock::DockItem;
use lotus_core::settings::DockSettings;
use lotus_core::window::{TrackedWindowKey, WindowInfo};
use lotus_dock::interaction::DockInteraction;
use lotus_dock::model::{DockModel, DockReorder, DockReorderRequest, SettingsImpact};
use lotus_dock::scene::DockPresenter;
use lotus_media::{MediaSessionId, MediaSnapshot};
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_windows::WindowHandle;
use lotus_windows::icon_hydrator::{DockIconClient, HydratedDockIcon};
use lotus_windows::search_catalog::ApplicationCatalogSnapshot;
use mascot::Mascot;
use projection::projected_items;
pub(super) use projection::{dock_anchor, metrics};
pub(super) use status_observation::{docked_status_items, status_items};

use crate::app::AppError;
use crate::app::applications::ApplicationView;
use crate::app::monitors::{
    MonitorPresentationInput, MonitorReplicaInput, MonitorReplicaTarget,
};
use crate::app::theme::theme_for;
use crate::app::visuals::{
    DockIcon, DockItem as SceneDockItem, DockMetrics, DockScene, MediaItem,
};

const NATIVE_ICON_SAMPLE_SCALE: u32 = 2;

pub(super) use lotus_dock::interaction::{DockInteractionIntent, DockInteractionOutcome};

pub(super) struct DockRuntime {
    status_owner: WindowHandle,
    model: DockModel,
    scene: DockScene,
    assets: DockAssets,
    interaction: DockInteraction,
    media: Option<MediaItem>,
    activity: HashMap<TrackedWindowKey, lotus_dock::activity::Activity>,
    recent_windows: HashMap<String, Vec<TrackedWindowKey>>,
    revision: u64,
    interaction_revision: u64,
    presenter: DockPresenter,
    mascot: Mascot,
    applications: Arc<ApplicationView>,
}

impl DockRuntime {
    pub(super) fn new(
        status_owner: WindowHandle,
        settings: DockSettings,
        windows: &[WindowInfo],
        applications: Arc<ApplicationView>,
        dpi: u32,
        drag_threshold: (u32, u32),
    ) -> Result<Self, AppError> {
        let metrics = metrics(&settings)?;
        let pinned_applications =
            pinned_application_assignments(&settings, applications.catalog());
        let items = projected_items(
            &settings,
            windows,
            applications.assignments(),
            &applications.catalog().applications,
            &pinned_applications,
        );
        let mut scene = Self::configured_scene(dpi, &settings, metrics)
            .ok_or(AppError::InvalidScene)?;
        scene.replace_status_items(docked_status_items(&settings, status_owner));
        let mut runtime = Self {
            status_owner,
            model: DockModel::new(settings, items),
            scene,
            assets: DockAssets::default(),
            interaction: DockInteraction::new(drag_threshold),
            media: None,
            activity: HashMap::new(),
            recent_windows: HashMap::new(),
            revision: 0,
            interaction_revision: 0,
            presenter: DockPresenter::default(),
            mascot: Mascot::default(),
            applications,
        };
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
        scene.set_anchor(dock_anchor(settings.dock_zone));
        scene.set_launcher_button_visible(settings.show_app_dock);
        let _ = scene.set_theme(theme_for(settings));
        scene.set_show_desktop_button(settings.show_desktop_button);
        Some(scene)
    }

    pub(super) fn rebuild(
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
        let final_items = self.scene_items();
        self.scene.transition_items(final_items, Instant::now());
        self.mark_changed();
        self.request_native_window_icons();
    }

    fn registered_application_for_item(
        &self,
        item: &DockItem,
    ) -> Option<lotus_core::application::RegisteredApplication> {
        self.applications
            .catalog()
            .application_index_for_key(&item.application_key)
            .and_then(|index| self.applications.catalog().application(index))
            .cloned()
    }

    fn projected_items(&self, windows: &[WindowInfo]) -> Vec<DockItem> {
        self.projected_items_for(self.model.projection_settings(), windows)
    }

    fn projected_items_for(
        &self,
        settings: &DockSettings,
        windows: &[WindowInfo],
    ) -> Vec<DockItem> {
        let pinned_applications =
            pinned_application_assignments(settings, self.applications.catalog());
        let started = Instant::now();
        let items = projected_items(
            settings,
            windows,
            self.applications.assignments(),
            &self.applications.catalog().applications,
            &pinned_applications,
        );
        lotus_windows::responsiveness::METRICS.record_dock_projection(started.elapsed());
        items
    }

    pub(super) fn set_dpi(&mut self, dpi: u32) -> Result<(), AppError> {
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

    pub(super) fn set_drag_threshold(&mut self, threshold: (u32, u32)) {
        self.interaction.set_drag_threshold(threshold);
    }

    // A task update changes pixels only. Keep it off the icon hydration,
    // geometry, replica reconstruction and input revision paths.
    pub(super) fn update_activity(
        &mut self,
        activity: HashMap<TrackedWindowKey, lotus_dock::activity::Activity>,
        monitors: &mut crate::app::monitors::MonitorDocks,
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
                    self.model.settings().show_app_badges,
                )
            })
        };
        self.scene.update_activity(group);
        monitors.update_activity(self.revision, &group);
        true
    }

    pub(super) fn refresh_scene_items(&mut self) {
        self.retain_current_window_icons();
        let scene_items = self.scene_items();
        if self.model.settings().show_app_dock && self.scene.has_departures() {
            self.scene.transition_items(scene_items, Instant::now());
        } else {
            self.scene.replace_items(scene_items);
        }
        self.mark_changed();
        self.request_native_window_icons();
    }

    pub(in crate::app) fn scene_items(&mut self) -> Vec<SceneDockItem> {
        let pixel_size = self
            .scene
            .icon_size_pixels()
            .saturating_mul(NATIVE_ICON_SAMPLE_SCALE);
        self.scene_items_at_size(pixel_size)
    }

    pub(in crate::app) fn scene_items_at_size(
        &mut self,
        pixel_size: u32,
    ) -> Vec<SceneDockItem> {
        if !self.model.settings().show_app_dock {
            return Vec::new();
        }
        let icons = self.assets.prepare_icons(
            self.model.items(),
            self.model.settings(),
            pixel_size,
        );
        projection::scene_items(
            self.model.items(),
            &icons,
            self.model.settings(),
            &self.activity,
        )
    }

    pub(super) fn advance_departure(&mut self, now: Instant) -> bool {
        if !self.scene.advance_departure(now) {
            return false;
        }
        self.mark_changed();
        true
    }

    pub(super) fn button_slots(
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
            let recent = self
                .recent_windows
                .get(&app.id)
                .and_then(|windows| windows.first());
            let start = slots.len();
            for window in &app.windows {
                let key = window.key();
                slots.push((key, item.bounds));
                if Some(&key) == recent {
                    let last = slots.len() - 1;
                    slots.swap(start, last);
                }
            }
        }
        slots
    }

    pub(super) fn prepare_monitor_presentation(
        &mut self,
        targets: Vec<MonitorReplicaTarget>,
    ) -> Result<MonitorPresentationInput<'_>, AppError> {
        let replicas = targets
            .into_iter()
            .map(|target| self.prepare_monitor_replica(target))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(MonitorPresentationInput {
            settings: self.model.settings(),
            revision: self.revision,
            replicas,
        })
    }

    fn prepare_monitor_replica(
        &mut self,
        target: MonitorReplicaTarget,
    ) -> Result<MonitorReplicaInput, AppError> {
        if target.dpi == 0 {
            return Err(AppError::InvalidScene);
        }
        let mut scene = self.scene.clone();
        scene.set_dpi(target.dpi);
        scene.set_hovered(None);
        scene.set_pressed(None);
        scene.cancel_drag();
        scene.set_mascot(self.mascot.icon());
        // Media is already in the cloned scene. Only status depends on the monitor.
        scene
            .replace_status_items(docked_status_items(self.model.settings(), target.owner));
        let icon_size = scene
            .icon_size_pixels()
            .saturating_mul(NATIVE_ICON_SAMPLE_SCALE);
        scene.transition_items(self.scene_items_at_size(icon_size), Instant::now());
        Ok(MonitorReplicaInput {
            slots: self.button_slots(&scene),
            owner: target.owner,
            scene,
            interaction_revision: self.interaction_revision,
        })
    }

    pub(super) const fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) const fn interaction_revision(&self) -> u64 {
        self.interaction_revision
    }

    fn invalidate_interaction(&mut self) {
        self.interaction.cancel(&mut self.scene);
        self.interaction_revision = self.interaction_revision.wrapping_add(1);
    }

    fn mark_changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
    pub(super) const fn settings(&self) -> &DockSettings {
        self.model.settings()
    }
    pub(super) fn items(&self) -> &[DockItem] {
        self.model.items()
    }

    pub(super) fn application_view(&self) -> &ApplicationView {
        &self.applications
    }

    pub(in crate::app) fn prepare_reorder(
        &self,
        request: &DockReorderRequest,
    ) -> Option<DockReorder> {
        self.model.prepare_reorder(request)
    }

    pub(in crate::app) fn preview_reorder(&mut self, reorder: DockReorder) {
        self.model.preview_reorder(reorder);
        self.invalidate_interaction();
        self.refresh_scene_items();
    }

    pub(in crate::app) fn confirm_reorder(&mut self) {
        // The scene already has the right order. Keep icons, hover, and any
        // windows that appeared during the write instead of rebuilding them.
        self.model.confirm_reorder();
    }

    pub(in crate::app) fn rollback_reorder(&mut self, windows: &[WindowInfo]) {
        self.model.discard_reorder();
        self.rebuild(windows, self.applications.clone());
    }

    pub(super) const fn scene(&self) -> &DockScene {
        &self.scene
    }

    pub(super) fn presentation(
        &mut self,
    ) -> (lotus_ui::presentation::Presentation<EmbeddedIcon>, bool) {
        let size = self.scene.desired_size();
        let departure_pending = self.scene.has_departures();
        let (presentation, needs_animation) =
            self.presenter
                .present(&self.scene, size.width(), size.height());
        (presentation, needs_animation || departure_pending)
    }

    pub(super) fn prepare_settings(
        &self,
        next: DockSettings,
    ) -> Result<Option<DockSettings>, AppError> {
        let next = next.normalized();
        let _metrics = metrics(&next)?;
        Ok(self
            .model
            .prepare_settings(next, self.model.items().to_vec())
            .map(|change| change.settings().clone()))
    }

    pub(super) fn commit_persisted_settings(
        &mut self,
        next: DockSettings,
        windows: &[WindowInfo],
        applications: Arc<ApplicationView>,
    ) -> Result<SettingsImpact, AppError> {
        let next = next.normalized();
        let metrics = metrics(&next)?;
        let dpi = self.scene.dpi();
        let retained_items = self.model.items().to_vec();
        let Some(change) = self.model.prepare_settings(next, retained_items) else {
            return Ok(SettingsImpact { changed: false });
        };
        let impact = self.model.commit_settings(change);
        if impact.changed {
            self.invalidate_interaction();
            self.applications = applications;
            let next_items = self.projected_items(windows);
            self.model.rebuild(next_items);
            self.assets.clear_custom_images();
            if let Some(media) = &mut self.media {
                media.show_metadata = self.model.settings().show_media_metadata;
            }
            let mut scene = Self::configured_scene(dpi, self.model.settings(), metrics)
                .ok_or(AppError::InvalidScene)?;
            if self.model.settings().show_media_controls
                && self.model.settings().media_zone == self.model.settings().dock_zone
            {
                scene.replace_media(self.media.clone());
            }
            scene.replace_status_items(docked_status_items(
                self.model.settings(),
                self.status_owner,
            ));
            self.scene = scene;
            self.reset_mascot_animation();
            self.refresh_scene_items();
        }
        Ok(impact)
    }

    pub(super) fn refresh_status(&mut self) -> bool {
        let next = docked_status_items(self.model.settings(), self.status_owner);
        if self.scene.status_items() == next {
            return false;
        }
        if self.scene.replace_status_items(next) {
            self.invalidate_interaction();
        }
        self.mark_changed();
        true
    }

    pub(super) fn advanced_color_changed(&mut self) {
        let _ = self.refresh_status();
        self.mark_changed();
    }

    pub(super) fn replace_media(
        &mut self,
        observed: Option<(&MediaSnapshot, MediaSessionId)>,
    ) -> bool {
        let media = observed.map(|(snapshot, session)| self.media_item(snapshot, session));
        if self.media == media {
            return false;
        }
        let settings = self.model.settings();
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

    pub(super) fn media(&self) -> Option<&MediaItem> {
        self.media.as_ref()
    }

    pub(super) fn mascot_animation_deadline(&mut self, visible: bool) -> Option<Instant> {
        self.mascot.deadline(visible, Instant::now())
    }

    pub(super) fn advance_mascot_animation(&mut self) -> bool {
        let Some(icon) = self.mascot.next_frame(Instant::now()) else {
            return false;
        };
        self.scene.set_mascot(DockIcon::Raster(icon));
        self.mark_changed();
        true
    }

    fn reset_mascot_animation(&mut self) {
        self.mascot = Mascot::load(self.model.settings().mascot_image_path.as_deref());
        self.scene.set_mascot(self.mascot.icon());
    }

    fn media_item(
        &mut self,
        snapshot: &MediaSnapshot,
        session: MediaSessionId,
    ) -> MediaItem {
        let artwork = self
            .assets
            .media_artwork(
                snapshot,
                self.model.items(),
                self.applications.catalog(),
                self.scene
                    .icon_size_pixels()
                    .saturating_mul(NATIVE_ICON_SAMPLE_SCALE),
            )
            .unwrap_or(DockIcon::Embedded(EmbeddedIcon::FluentMusic));
        projection::media_item(
            snapshot,
            session,
            artwork,
            self.model.settings().show_media_metadata,
        )
    }

    pub(in crate::app) fn drain_hydrated_window_icons(
        &mut self,
        results: impl IntoIterator<Item = HydratedDockIcon>,
    ) -> bool {
        let icon_size = self
            .scene
            .icon_size_pixels()
            .saturating_mul(NATIVE_ICON_SAMPLE_SCALE);
        let changed = self.assets.drain(
            self.model.items(),
            self.model.settings(),
            icon_size,
            results,
        );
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
            .request(self.model.items(), self.model.settings(), pixel_size);
    }

    fn retain_current_window_icons(&mut self) {
        let pixel_size = self
            .scene
            .icon_size_pixels()
            .saturating_mul(NATIVE_ICON_SAMPLE_SCALE);
        self.assets
            .retain(self.model.items(), self.model.settings(), pixel_size);
    }

    pub(in crate::app) fn attach_icon_hydrator(&mut self, icon_hydrator: DockIconClient) {
        self.assets.attach(icon_hydrator);
        self.request_native_window_icons();
    }
}

fn pinned_application_assignments(
    settings: &DockSettings,
    catalog: &ApplicationCatalogSnapshot,
) -> Vec<PinnedApplicationAssignment> {
    settings
        .pinned_apps
        .iter()
        .map(|pin| {
            lotus_core::application::LaunchSpec::new(
                &pin.launch_target,
                pin.arguments.as_deref(),
            )
            .and_then(|launch| {
                catalog
                    .key_for_pin(
                        &pin.id,
                        pin.app_user_model_id.as_deref(),
                        &launch,
                        &pin.match_executables,
                    )
                    .map(|key| PinnedApplicationAssignment {
                        registered_index: catalog.application_index_for_key(&key),
                        key,
                    })
            })
            .unwrap_or_else(|| PinnedApplicationAssignment {
                key: ApplicationKey::from_launch_fallback(
                    &lotus_core::application::LaunchSpec::new(
                        &pin.launch_target,
                        pin.arguments.as_deref(),
                    )
                    .unwrap_or_else(|| {
                        lotus_core::application::LaunchSpec {
                            target: pin.launch_target.clone(),
                            arguments: pin.arguments.clone(),
                        }
                    }),
                ),
                registered_index: None,
            })
        })
        .collect()
}
