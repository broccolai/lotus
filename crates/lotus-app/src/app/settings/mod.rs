mod applications;
mod assets;
mod events;
mod pickers;
mod preview;
mod preview_apps;
mod preview_update;
mod surface;
mod updates;

use std::collections::HashMap;
use std::time::Instant;

pub(in crate::app) use applications::application_records;
pub(in crate::app) use events::{ApplicationPreviewRefresh, SettingsCommand};
use lotus_core::dock::DockItem;
use lotus_core::settings::{ApplicationIconOverride, DockSettings, UpdateChannel};
use lotus_settings::scene::{
    SettingsAction, SettingsApplicationRecord, SettingsPointerCapture, SettingsScene,
    SettingsSubmission, SettingsUpdateActivity,
};
use lotus_settings_protocol::{AppPage, AppRequest, Setup, SetupMode, UpdateAction};
use lotus_windows::graphics::{DeviceState, GraphicsDevice};
use lotus_windows::icon_hydrator::{
    HydratedSettingsIcon, SettingsIconClient, SettingsIconRequest, SettingsIconTarget,
};
use lotus_windows::interaction::PointerCursor;
use lotus_windows::responsiveness::{LayoutOperation, METRICS};
use lotus_windows::search_catalog::ApplicationCatalogSnapshot;
use lotus_windows::startup::StartupMode;
use lotus_windows::update::{Release, UpdateResult, UpdateStartError};
use lotus_windows::window::{
    SettingsEvent, SettingsKey as WindowSettingsKey, SettingsWindow,
};
pub(in crate::app) use pickers::{ApplicationIconOutcome, ColorOutcome, ColorTarget};
pub(in crate::app) use preview::{
    PreviewReplies, PreviewSetupStage, merge_preview_settings, preview_settings,
};
use surface::SettingsSurface;
use updates::SettingsUpdates;

use crate::app::AppError;

pub(in crate::app) struct SettingsRuntime {
    surface: SettingsSurface,
    scene: SettingsScene,
    dragging_slider: Option<lotus_settings::scene::SettingsSlider>,
    dragging_scrollbar: Option<u32>,
    pointer_capture: Option<SettingsPointerCapture>,
    icon_hydrator: SettingsIconClient,
    hydrated_icons: HashMap<String, HydratedSettingsIcon>,
    expected_icons: HashMap<String, SettingsIconRequest>,
    icon_settings_revision: u64,
    updates: SettingsUpdates,
    integration_allowed: bool,
    preview: preview::SettingsPreview,
}

impl SettingsRuntime {
    pub(in crate::app) fn new(
        window: SettingsWindow,
        settings: DockSettings,
        installed: bool,
        updates_allowed: bool,
        integration_allowed: bool,
        icon_hydrator: SettingsIconClient,
    ) -> Result<Self, AppError> {
        let scene = SettingsScene::new(window.dpi(), settings, installed)
            .ok_or(AppError::InvalidSettingsScene)?;

        Ok(Self {
            surface: SettingsSurface::new(window),
            scene,
            dragging_slider: None,
            dragging_scrollbar: None,
            pointer_capture: None,
            icon_hydrator,
            hydrated_icons: HashMap::new(),
            expected_icons: HashMap::new(),
            icon_settings_revision: 0,
            updates: SettingsUpdates::new(updates_allowed),
            integration_allowed,
            preview: preview::SettingsPreview::default(),
        })
    }

    pub(in crate::app) fn open(
        &mut self,
        applied: &DockSettings,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        if self.surface.is_visible() {
            self.surface.focus();
            return Ok(());
        }
        self.surface.use_material(applied);
        self.scene.end_onboarding();
        self.scene.mark_applied(applied.clone());
        self.show(graphics)
    }

    pub(in crate::app) fn open_onboarding(
        &mut self,
        applied: &DockSettings,
        required: bool,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let mode = if required {
            SetupMode::Required
        } else {
            SetupMode::Replay
        };
        if self.open_preview_at(
            applied,
            None,
            Some(Setup {
                mode,
                options: applied.setup_options(),
            }),
        ) {
            self.surface.hide();
            return Ok(());
        }
        self.close_preview();
        self.open_native_onboarding(applied, required, graphics)
    }

    fn open_native_onboarding(
        &mut self,
        applied: &DockSettings,
        required: bool,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.surface.use_material(applied);
        self.scene.begin_onboarding(applied.clone(), required);
        self.show(graphics)
    }

    fn show(&mut self, graphics: &mut DeviceState) -> Result<(), AppError> {
        self.surface.show(&mut self.scene, graphics)
    }

    pub(in crate::app) fn hide(&mut self) {
        self.close_preview();
        self.cancel_update_offer();
        self.scene.close_font_picker();
        self.surface.set_pointer_cursor(PointerCursor::Arrow);
        self.dragging_slider = None;
        self.dragging_scrollbar = None;
        self.pointer_capture = None;
        self.clear_icon_caches();
        self.surface.hide();
    }

    pub(in crate::app) const fn is_visible(&self) -> bool {
        self.surface.is_visible()
    }

    pub(in crate::app) fn open_preview(&mut self, applied: &DockSettings) -> bool {
        self.open_preview_at(applied, None, None)
    }

    fn open_preview_at(
        &mut self,
        applied: &DockSettings,
        focus: Option<&SettingsApplicationRecord>,
        setup: Option<Setup>,
    ) -> bool {
        if self.is_visible() && setup.is_none() {
            return false;
        }
        match self.preview.open(
            applied,
            self.updates.allowed(),
            self.integration_allowed,
            focus,
            setup,
        ) {
            Ok(open) => open,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => {
                lotus_windows::diagnostics::record_error(
                    "settings.preview_open_failed",
                    &error,
                );
                false
            }
        }
    }

    pub(in crate::app) fn close_preview(&mut self) {
        if self.preview.has_session() {
            self.icon_hydrator.request_settings(Vec::new());
        }
        self.preview.close();
        self.updates.discard_preview_offer();
    }

    pub(in crate::app) fn preview_foreground_owner(
        &self,
    ) -> Option<lotus_windows::WindowHandle> {
        self.preview.foreground_owner()
    }

    pub(in crate::app) fn open_preview_for_app(
        &mut self,
        settings: &DockSettings,
        record: &SettingsApplicationRecord,
    ) -> bool {
        self.open_preview_at(settings, Some(record), None)
    }

    pub(in crate::app) fn begin_preview_setup(&mut self, settings: &DockSettings) -> bool {
        self.preview.begin_setup_replay(settings)
    }

    pub(in crate::app) fn preview_setup_stage(&self) -> Option<PreviewSetupStage> {
        self.preview.setup_stage()
    }

    pub(in crate::app) fn set_preview_setup_stage(
        &mut self,
        generation: u64,
        stage: Option<PreviewSetupStage>,
    ) {
        self.preview.set_setup_stage(generation, stage);
    }

    pub(in crate::app) fn recover_preview_setup(
        &mut self,
        settings: &DockSettings,
        graphics: &mut DeviceState,
    ) -> Result<bool, AppError> {
        if !self.preview.required_setup_disconnected() {
            return Ok(false);
        }
        self.close_preview();
        self.open_native_onboarding(settings, true, graphics)?;
        Ok(true)
    }

    pub(in crate::app) fn preview_request(
        &self,
    ) -> Option<(u64, lotus_settings_protocol::Request, PreviewReplies)> {
        self.preview.next()
    }

    pub(in crate::app) fn pick_preview_mascot(
        &mut self,
        directory: &std::path::Path,
    ) -> lotus_settings_protocol::MascotPick {
        self.preview.pick_mascot(directory)
    }

    pub(in crate::app) fn preview_imported_mascot(&self) -> Option<&str> {
        self.preview.imported_mascot()
    }

    pub(in crate::app) fn preview_app_request(
        &mut self,
        request: AppRequest,
        settings: &DockSettings,
        catalog: &ApplicationCatalogSnapshot,
        items: &[DockItem],
        directory: &std::path::Path,
    ) -> AppPage {
        let (page, icons) = self
            .preview
            .app_request(request, settings, catalog, items, directory);
        self.icon_hydrator.request_settings(icons);
        page
    }

    pub(in crate::app) fn merge_preview_app_icons(&self, candidate: &mut DockSettings) {
        self.preview.merge_app_icons(candidate);
    }

    pub(in crate::app) fn preview_app_icons_saved(
        &mut self,
        generation: u64,
        applied: &DockSettings,
    ) {
        self.preview.app_icons_saved(generation, applied);
    }

    pub(in crate::app) fn diagnostic_surface_state(&self) -> (bool, bool, bool) {
        self.surface.diagnostic_state()
    }

    pub(in crate::app) fn owner(&self) -> lotus_windows::WindowHandle {
        self.surface.owner()
    }

    pub(in crate::app) fn draft(&self) -> &DockSettings {
        self.scene.draft()
    }

    pub(in crate::app) fn set_applications(
        &mut self,
        applications: Vec<SettingsApplicationRecord>,
    ) {
        let _ = self.scene.set_applications(applications);
    }

    pub(in crate::app) fn open_application_manager(&mut self, id: &str) {
        let _ = self.scene.open_application_manager(id);
    }

    pub(in crate::app) fn set_dpi(&mut self, dpi: u32) {
        if self.scene.set_dpi(dpi) {
            self.pointer_cancelled();
            self.surface.set_layout_dpi(self.scene.effective_dpi());
        }
    }

    pub(in crate::app) fn onboarding_active(&self) -> bool {
        self.scene.onboarding_required()
    }

    pub(in crate::app) fn end_onboarding(&mut self) {
        self.scene.end_onboarding();
    }

    pub(in crate::app) fn page_is_apps(&self) -> bool {
        self.scene.page() == lotus_settings::scene::SettingsPage::Apps
    }

    fn application_query(&self) -> &str {
        self.scene.application_query()
    }

    fn set_application_query(&mut self, query: &str) -> bool {
        self.scene.set_application_query(query)
    }

    pub(in crate::app) fn applications_are_empty(&self) -> bool {
        self.scene.applications().is_empty()
    }

    pub(in crate::app) fn applications_snapshot(&self) -> Vec<SettingsApplicationRecord> {
        self.scene.applications().to_vec()
    }

    pub(in crate::app) fn reset_application_icon_override(&mut self, id: &str) {
        self.scene.reset_application_icon_override(id);
    }

    pub(in crate::app) fn merged_application_icon_overrides(
        &self,
        current: &DockSettings,
    ) -> Vec<ApplicationIconOverride> {
        self.scene.merge_application_icon_overrides(current)
    }

    pub(in crate::app) fn submission(&self) -> SettingsSubmission {
        self.scene.submission()
    }

    pub(in crate::app) fn complete_save(
        &mut self,
        submitted: Option<&SettingsSubmission>,
        applied: DockSettings,
        requires_restart: bool,
    ) -> bool {
        let ready = self
            .scene
            .complete_save(submitted, applied, requires_restart);
        self.pointer_cancelled();
        self.invalidate();
        ready
    }

    pub(in crate::app) fn apply_material(&mut self, applied: &DockSettings) {
        self.surface.use_material(applied);
    }

    pub(in crate::app) fn set_update_activity(&mut self, activity: SettingsUpdateActivity) {
        let _ = self.scene.set_update_activity(activity);
    }

    pub(in crate::app) fn offer_update(
        &mut self,
        release: Release,
        installed: bool,
    ) -> bool {
        if !self.is_visible() {
            return false;
        }
        let changed = self.scene.show_update_prompt(
            release.version.clone(),
            &release.notes,
            installed,
        );
        self.updates.offer(release);
        if changed {
            self.pointer_cancelled();
            self.invalidate();
        }
        true
    }

    pub(in crate::app) fn take_update_offer(&mut self) -> Option<Release> {
        let offer = self.updates.take_offer()?;
        let _ = self.scene.dismiss_update_prompt();
        self.invalidate();
        Some(offer)
    }

    pub(in crate::app) fn pending_update_page_url(&self) -> Option<&str> {
        self.updates
            .pending_offer()
            .map(|release| release.page_url.as_str())
    }

    pub(in crate::app) fn cancel_update_offer(&mut self) {
        if self.updates.take_offer().is_none() {
            return;
        }
        let _ = self.scene.dismiss_update_prompt();
        let _ = self.scene.set_update_activity(SettingsUpdateActivity::Idle);
        self.invalidate();
    }

    pub(in crate::app) fn invalidate(&mut self) {
        self.surface.invalidate();
    }

    pub(in crate::app) fn recover_surface(
        &mut self,
        device: &GraphicsDevice,
    ) -> Result<(), AppError> {
        self.surface.recover(device)
    }

    pub(in crate::app) fn drain_events_up_to(
        &mut self,
        limit: usize,
    ) -> Vec<SettingsEvent> {
        self.surface.drain_events_up_to(limit)
    }

    pub(in crate::app) fn has_pending_events(&self) -> bool {
        self.surface.has_pending_events() || self.preview.pending()
    }

    fn resize(
        &mut self,
        graphics: &mut DeviceState,
        width: u32,
        height: u32,
    ) -> Result<(), AppError> {
        let previous_size = self.scene.desired_size();
        let result = self
            .surface
            .resize(&mut self.scene, graphics, width, height);
        if self.scene.desired_size() != previous_size {
            self.pointer_cancelled();
        }
        result
    }

    fn pointer_moved(&mut self, x: i32, y: i32) -> Option<SettingsAction> {
        let style_started = Instant::now();
        let style = u32::try_from(x).ok().zip(u32::try_from(y).ok()).map_or(
            lotus_settings::scene::SettingsPointerStyle::Default,
            |(x, y)| self.scene.pointer_style(x, y),
        );
        METRICS.record_layout(LayoutOperation::SettingsPointer, style_started.elapsed());
        let cursor = if self.dragging_scrollbar.is_some() {
            PointerCursor::Arrow
        } else if self.dragging_slider.is_some() {
            PointerCursor::HorizontalResize
        } else {
            settings_pointer_cursor(style)
        };
        self.surface.set_pointer_cursor(cursor);

        if let Some(grab_offset) = self.dragging_scrollbar {
            if self.scene.set_scrollbar_from_pointer(y, grab_offset) {
                self.invalidate();
                return Some(SettingsAction::Changed);
            }
            return None;
        }

        if let Some(slider) = self.dragging_slider {
            let started = Instant::now();
            let Some((x, y)) = u32::try_from(x).ok().zip(u32::try_from(y).ok()) else {
                METRICS.record_layout(LayoutOperation::SettingsPointer, started.elapsed());
                return None;
            };
            self.scene.pointer_move(x, y);
            let action = self.scene.set_slider_from_pointer(slider, x);
            METRICS.record_layout(LayoutOperation::SettingsPointer, started.elapsed());
            return Some(action);
        }
        let started = Instant::now();
        let Some((x, y)) = u32::try_from(x).ok().zip(u32::try_from(y).ok()) else {
            METRICS.record_layout(LayoutOperation::SettingsPointer, started.elapsed());
            return None;
        };
        if self.scene.pointer_move(x, y) {
            self.invalidate();
        }
        METRICS.record_layout(LayoutOperation::SettingsPointer, started.elapsed());
        None
    }

    fn pointer_left(&mut self) {
        self.surface.set_pointer_cursor(PointerCursor::Arrow);
        if self.scene.set_hovered(None) {
            self.invalidate();
        }
    }

    fn pointer_pressed(&mut self, x: u32, y: u32) -> Option<SettingsAction> {
        let started = Instant::now();
        self.scene.pointer_move(x, y);
        self.dragging_scrollbar = self.scene.scrollbar_press(x, y);
        if self.dragging_scrollbar.is_some() {
            self.dragging_slider = None;
            self.pointer_capture = None;
            self.invalidate();
            METRICS.record_layout(LayoutOperation::SettingsPointer, started.elapsed());
            return Some(SettingsAction::Changed);
        }
        self.dragging_slider = self.scene.slider_at(x, y);
        self.pointer_capture = self
            .dragging_slider
            .is_none()
            .then(|| self.scene.capture_pointer(x, y))
            .flatten();
        let action = self
            .dragging_slider
            .map(|slider| self.scene.set_slider_from_pointer(slider, x));
        METRICS.record_layout(LayoutOperation::SettingsPointer, started.elapsed());
        action
    }

    fn pointer_released(&mut self, x: i32, y: i32) -> Option<SettingsAction> {
        if self.dragging_scrollbar.take().is_some() {
            self.dragging_slider = None;
            self.pointer_capture = None;
            self.surface.set_pointer_cursor(PointerCursor::Arrow);
            return None;
        }
        if self.dragging_slider.take().is_some() {
            self.pointer_capture = None;
            let cursor = u32::try_from(x).ok().zip(u32::try_from(y).ok()).map_or(
                PointerCursor::Arrow,
                |(x, y)| {
                    let started = Instant::now();
                    let style = self.scene.pointer_style(x, y);
                    METRICS
                        .record_layout(LayoutOperation::SettingsPointer, started.elapsed());
                    settings_pointer_cursor(style)
                },
            );
            self.surface.set_pointer_cursor(cursor);
            return None;
        }
        let capture = self.pointer_capture.take()?;
        Some(self.activation_at(capture, x, y))
    }

    fn pointer_cancelled(&mut self) {
        self.dragging_slider = None;
        self.dragging_scrollbar = None;
        self.pointer_capture = None;
        self.surface.set_pointer_cursor(PointerCursor::Arrow);
    }

    fn activation_at(
        &mut self,
        capture: SettingsPointerCapture,
        x: i32,
        y: i32,
    ) -> SettingsAction {
        u32::try_from(x).ok().zip(u32::try_from(y).ok()).map_or(
            SettingsAction::None,
            |(x, y)| {
                let started = Instant::now();
                let action = self.scene.release_pointer(capture, x, y);
                METRICS.record_layout(LayoutOperation::SettingsPointer, started.elapsed());
                action
            },
        )
    }

    fn scrolled(&mut self, direction: i32) -> bool {
        if !self.scene.scroll(direction) {
            return false;
        }
        self.pointer_cancelled();
        let entered_apps = self.page_is_apps() && !self.scene.font_picker_open();
        self.invalidate();
        entered_apps
    }

    fn translated_key(&mut self, key: WindowSettingsKey) -> SettingsAction {
        if self.scene.font_picker_open()
            && matches!(key, WindowSettingsKey::Space | WindowSettingsKey::Save)
        {
            return SettingsAction::None;
        }
        let key = match key {
            WindowSettingsKey::Escape => lotus_settings::scene::SettingsKey::Escape,
            WindowSettingsKey::Enter | WindowSettingsKey::Space => {
                lotus_settings::scene::SettingsKey::Activate
            }
            WindowSettingsKey::Tab { reverse: false } => {
                lotus_settings::scene::SettingsKey::Tab
            }
            WindowSettingsKey::Tab { reverse: true } => {
                lotus_settings::scene::SettingsKey::ReverseTab
            }
            WindowSettingsKey::Left => lotus_settings::scene::SettingsKey::Left,
            WindowSettingsKey::Right => lotus_settings::scene::SettingsKey::Right,
            WindowSettingsKey::Up => lotus_settings::scene::SettingsKey::Up,
            WindowSettingsKey::Down => lotus_settings::scene::SettingsKey::Down,
            WindowSettingsKey::Save if self.scene.update_prompt().is_some() => {
                return SettingsAction::None;
            }
            WindowSettingsKey::Save if self.scene.can_apply() => {
                return SettingsAction::Apply(Box::new(
                    self.scene.draft().clone().normalized(),
                ));
            }
            WindowSettingsKey::Backspace
            | WindowSettingsKey::Save
            | WindowSettingsKey::Paste => {
                return SettingsAction::None;
            }
        };
        self.scene.key(key)
    }

    pub(in crate::app) fn clear_icon_caches(&mut self) {
        self.hydrated_icons.clear();
        self.expected_icons.clear();
        let _ = self.scene.retain_application_icons(&[]);
        if !self.preview.has_session() {
            self.icon_hydrator.request_settings(Vec::new());
        }
        self.icon_settings_revision = self.icon_settings_revision.wrapping_add(1);
    }

    pub(in crate::app) fn choose_color(&mut self, target: ColorTarget) -> ColorOutcome {
        let owner = self.owner();
        pickers::choose_color(&mut self.scene, owner, target)
    }

    pub(in crate::app) fn choose_mascot_image(
        &mut self,
        settings_directory: &std::path::Path,
    ) -> pickers::MascotImageOutcome {
        pickers::choose_mascot_image(self.owner(), settings_directory, &mut self.scene)
    }

    pub(in crate::app) fn choose_application_icon(
        &mut self,
        id: &str,
        settings_directory: &std::path::Path,
    ) -> ApplicationIconOutcome {
        let applications = self.applications_snapshot();
        pickers::choose_application_icon(
            id,
            self.owner(),
            settings_directory,
            &mut self.scene,
            &applications,
        )
    }

    pub(in crate::app) fn start_update_check(&mut self) -> Result<bool, UpdateStartError> {
        let started = self
            .updates
            .start_check(self.scene.draft().update_channel)?;
        if started {
            self.set_update_activity(SettingsUpdateActivity::Checking);
        }
        Ok(started)
    }

    pub(in crate::app) fn start_update_download(
        &mut self,
        release: Release,
    ) -> Result<bool, UpdateStartError> {
        let started = self.updates.start_download(release)?;
        if started {
            self.set_update_activity(SettingsUpdateActivity::Installing);
        }
        Ok(started)
    }

    pub(in crate::app) fn preview_update(
        &mut self,
        action: UpdateAction,
        channel: UpdateChannel,
        mode: StartupMode,
    ) {
        self.updates
            .preview_action(&self.preview, action, channel, mode);
    }

    pub(in crate::app) fn drain_update_results(&mut self) -> Vec<UpdateResult> {
        self.updates.drain_results(&self.preview)
    }

    pub(in crate::app) fn hydrate_application_previews(
        &mut self,
        applications: &ApplicationCatalogSnapshot,
        dock_items: &[DockItem],
    ) {
        if self.is_visible() {
            applications::hydrate_previews(self, applications, dock_items);
        }
    }

    pub(in crate::app) fn drain_hydrated_application_icons(
        &mut self,
        results: impl IntoIterator<Item = HydratedSettingsIcon>,
    ) -> bool {
        let mut changed = false;
        for result in results {
            if matches!(result.target, SettingsIconTarget::Preview { .. }) {
                self.preview.thumbnail(result);
                continue;
            }
            if result.pixel_size != applications::PREVIEW_ICON_PIXEL_SIZE
                || result.settings_revision != self.icon_settings_revision
                || !self
                    .expected_icons
                    .get(&result.identity)
                    .is_some_and(|expected| {
                        expected.icon_source == result.icon_source
                            && expected.custom_image_path == result.custom_image_path
                            && expected.pixel_size == result.pixel_size
                            && expected.settings_revision == result.settings_revision
                    })
            {
                continue;
            }
            let Some(icon) = result.icon.clone() else {
                continue;
            };
            if self
                .hydrated_icons
                .get(&result.identity)
                .is_some_and(|current| current.icon.as_ref() == Some(&icon))
            {
                continue;
            }
            let identity = result.identity.clone();
            self.hydrated_icons.insert(identity.clone(), result);
            changed |= self.scene.set_application_icon(&identity, icon);
        }
        self.preview.flush_thumbnails();
        changed
    }

    pub(in crate::app) fn render_frame(
        &mut self,
        pass: &mut lotus_ui::frame::FramePass,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        assets::render_frame(self, pass, graphics)
    }
}

fn settings_pointer_cursor(
    style: lotus_settings::scene::SettingsPointerStyle,
) -> PointerCursor {
    match style {
        lotus_settings::scene::SettingsPointerStyle::Default => PointerCursor::Arrow,
        lotus_settings::scene::SettingsPointerStyle::Action => PointerCursor::Hand,
        lotus_settings::scene::SettingsPointerStyle::HorizontalAdjustment => {
            PointerCursor::HorizontalResize
        }
    }
}
