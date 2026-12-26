mod actions;
mod assets;
mod events;
mod input_work;
mod surface;
pub(crate) mod usage;

use std::rc::Rc;

use assets::LauncherAssets;
use lotus_core::application::ApplicationEntry;
use lotus_core::settings::{DockSettings, SettingsChanges};
use lotus_search::command::CommandId;
use lotus_search::controller::{SearchController, SearchMode, SearchSubmission};
use lotus_search::scene::SearchPresentation;
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_ui::frame::FramePass;
use lotus_ui::geometry::NonZeroPhysicalSize;
use lotus_ui::theme::Theme;
use lotus_windows::assets::icon_hydrator::{HydratedLauncherIcon, LauncherIconClient};
use lotus_windows::graphics::{DeviceRecovery, DeviceState};
use lotus_windows::system::clock::local_time;
use lotus_windows::window::{DockWindow, SearchEvent, SearchPlacement, SearchWindow};
use surface::LauncherSurface;

use crate::applications::LauncherCatalog;
use crate::error::AppError;
use crate::features::search::usage::UsageHistory;
use crate::presentation::theme::theme_for;

type DockIcon = lotus_ui::icon::Icon<EmbeddedIcon>;
type LauncherResult = lotus_search::scene::LauncherResult<EmbeddedIcon>;
type LauncherScene = lotus_search::scene::LauncherScene<EmbeddedIcon>;

pub(crate) struct LauncherRuntime {
    surface: LauncherSurface,
    controller: SearchController,
    input_work: input_work::InputWork,
    files: input_work::FileWork,
    usage_store: UsageHistory,
    assets: LauncherAssets,
    scene: Option<LauncherScene>,
    result_generation: u64,
    available_size: Option<NonZeroPhysicalSize>,
    presentation: Option<SearchPresentation>,
    theme: Theme,
    settings: Rc<DockSettings>,
}

pub(crate) enum LauncherEventOutcome {
    None,
    PasteRequested,
    Submission(SearchSubmission),
}

impl LauncherRuntime {
    pub(crate) fn new(
        window: SearchWindow,
        settings: Rc<DockSettings>,
        theme: &Theme,
        usage: lotus_search::usage::SearchUsage,
        usage_store: UsageHistory,
        icon_hydrator: LauncherIconClient,
        commands: lotus_search::command::CommandSet,
    ) -> Self {
        Self {
            surface: LauncherSurface::new(window),
            input_work: input_work::InputWork::default(),
            files: input_work::FileWork::default(),
            controller: SearchController::new(
                usize::try_from(settings.search_result_limit).unwrap_or(8),
                usage,
                commands,
            ),
            usage_store,
            assets: LauncherAssets::new(icon_hydrator),
            scene: None,
            result_generation: 0,
            available_size: None,
            presentation: None,
            theme: theme.clone(),
            settings,
        }
    }

    pub(crate) const fn is_visible(&self) -> bool {
        self.surface.is_visible()
    }

    pub(crate) fn diagnostic_surface_state(&self) -> (bool, bool, bool) {
        self.surface.diagnostic_state()
    }

    pub(crate) fn open(
        &mut self,
        dock: &DockWindow,
        catalog: LauncherCatalog<'_>,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        if graphics.ready().is_none() {
            return Err(AppError::GraphicsUnavailable);
        }

        self.input_work.cancel();
        self.files.cancel();
        self.controller
            .begin(catalog.revision(), || catalog.compose());
        let placement = SearchPlacement::for_window(dock.handle())?;
        self.available_size = Some(placement.maximum_size());
        self.rebuild_scene(placement.dpi())?;

        let scene = self.scene.as_ref().ok_or(AppError::InvalidLauncherScene)?;
        let desired = scene.desired_size();
        self.surface.open(&placement, desired, graphics)?;
        self.presentation = Some(SearchPresentation::new(scene));
        Ok(())
    }

    pub(crate) fn prepare_presentation(
        &mut self,
        catalog: LauncherCatalog<'_>,
        dpi: u32,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        if self.surface.has_graphics_surface() {
            return Ok(());
        }

        self.input_work.cancel();
        self.files.cancel();
        self.controller
            .begin(catalog.revision(), || catalog.compose());
        self.rebuild_scene(dpi)?;
        let size = self
            .scene
            .as_ref()
            .ok_or(AppError::InvalidLauncherScene)?
            .desired_size();
        self.surface.prepare_hidden(size, graphics)
    }

    pub(crate) const fn presentation_ready(&self) -> bool {
        self.surface.presentation_ready()
    }

    pub(crate) fn refresh_catalog_if_ready(
        &mut self,
        dock: &DockWindow,
        catalog: LauncherCatalog<'_>,
        graphics: &mut DeviceState,
    ) -> Result<bool, AppError> {
        if !self
            .controller
            .refresh_catalog(catalog.revision(), || catalog.compose())
        {
            return Ok(false);
        }

        if !self.is_visible() || self.controller.mode() != SearchMode::Applications {
            return Ok(false);
        }

        self.refresh_results(dock, graphics)?;
        Ok(true)
    }

    pub(crate) fn drain_hydrated_icons(
        &mut self,
        results: impl IntoIterator<Item = HydratedLauncherIcon>,
    ) -> bool {
        let Some(scene) = &mut self.scene else {
            return false;
        };
        let changed = self.assets.drain(scene, results);
        if changed && self.is_visible() {
            self.invalidate();
            return true;
        }
        false
    }

    pub(crate) fn hide(&mut self) {
        self.input_work.cancel();
        self.files.cancel();
        if let Some(scene) = &mut self.scene {
            scene.press_result(None);
        }
        self.presentation = None;
        self.surface.hide();
    }

    pub(crate) fn suspend_for_child_popup(&mut self) {
        self.surface.suspend_for_child_popup();
    }

    pub(crate) fn resume_after_child_popup_if_visible(&mut self, restore_focus: bool) {
        self.surface
            .resume_after_child_popup_if_visible(restore_focus);
    }

    fn refresh_results(
        &mut self,
        dock: &DockWindow,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let size_before = self.desired_size();
        self.rebuild_scene(self.surface.dpi())?;
        if self.desired_size() != size_before {
            self.apply_geometry_if_changed(dock, graphics, false)?;
        }
        self.invalidate();
        Ok(())
    }

    fn rebuild_scene(&mut self, dpi: u32) -> Result<(), AppError> {
        let configured_limit =
            usize::try_from(self.settings.search_result_limit).unwrap_or(8);
        let limit = self.available_size.map_or(configured_limit, |available| {
            configured_limit.min(LauncherScene::result_capacity(dpi, available))
        });
        let _ = self.controller.set_result_limit(limit);
        let results = self.result_rows();
        let mut scene = LauncherScene::new(
            dpi,
            self.controller.query(),
            self.controller.mode(),
            results,
            self.controller.selected_index(),
        )
        .ok_or(AppError::InvalidLauncherScene)?;
        scene.set_available_size(self.available_size);
        let _ = scene.set_theme(self.theme.clone());
        scene.set_result_viewport(
            self.controller.visible_start(),
            self.controller.total_results(),
        );
        scene.set_query_cursor(self.controller.query_cursor());
        let _ = scene.set_footer_time(local_time(self.settings.use_24_hour_time));
        self.assets
            .bind(&mut scene, self.controller.results(), &self.settings);
        // Old row coordinates must not carry over to a replacement result list.
        self.result_generation = self.result_generation.wrapping_add(1);
        self.surface.discard_result_pointer();
        self.scene = Some(scene);
        Ok(())
    }

    fn result_rows(&self) -> Vec<LauncherResult> {
        if let Some(calculation) = self.controller.selected_calculation() {
            return vec![LauncherResult::calculator(
                format!("= {}", calculation.value),
                DockIcon::Embedded(EmbeddedIcon::Calculator),
            )];
        }
        if self.controller.mode() == SearchMode::Commands {
            return self
                .controller
                .commands()
                .iter()
                .map(|entry| LauncherResult::command(entry.title, command_icon(entry.id)))
                .collect();
        }

        self.controller
            .results()
            .map(|entry| LauncherResult::new(&entry.name))
            .chain(self.controller.files().map(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let parent = path
                    .parent()
                    .and_then(std::path::Path::file_name)
                    .unwrap_or_default()
                    .to_string_lossy();
                LauncherResult {
                    title: format!("{name}  ·  {parent}"),
                    icon: Some(DockIcon::Embedded(EmbeddedIcon::File)),
                    kind: lotus_search::scene::LauncherResultKind::File,
                }
            }))
            .collect()
    }

    pub(crate) fn record_successful_launch(
        &mut self,
        entry: &ApplicationEntry,
        query: &str,
    ) {
        if self.controller.record_launch(entry, query) {
            self.usage_store.save(self.controller.usage());
        }
    }

    pub(crate) fn invalidate(&mut self) {
        self.surface.invalidate();
    }

    pub(crate) fn recover_surface(
        &mut self,
        device: &DeviceRecovery<'_>,
    ) -> Result<(), AppError> {
        self.surface.recover(device)
    }

    pub(crate) fn refresh_placement(
        &mut self,
        dock: &DockWindow,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.apply_geometry_if_changed(dock, graphics, true)
    }

    fn apply_geometry_if_changed(
        &mut self,
        dock: &DockWindow,
        graphics: &mut DeviceState,
        reposition: bool,
    ) -> Result<(), AppError> {
        let placement = SearchPlacement::for_window(dock.handle())?;
        let available_size = Some(placement.maximum_size());
        if self.available_size != available_size
            || self
                .scene
                .as_ref()
                .is_none_or(|scene| scene.dpi() != placement.dpi())
        {
            self.available_size = available_size;
            self.rebuild_scene(placement.dpi())?;
            self.invalidate();
        }
        let desired = self
            .scene
            .as_ref()
            .ok_or(AppError::InvalidLauncherScene)?
            .desired_size();
        self.surface
            .apply_geometry(&placement, desired, graphics, reposition)
    }

    fn desired_size(&self) -> Option<lotus_search::scene::LauncherSize> {
        self.scene.as_ref().map(LauncherScene::desired_size)
    }

    pub(crate) fn discard_surface(&mut self) {
        self.surface.discard();
    }

    pub(crate) fn render_frame(&mut self, pass: &mut FramePass) -> Result<(), AppError> {
        if !self.is_visible()
            && (!self.surface.has_graphics_surface() || self.surface.presentation_ready())
        {
            self.surface.stop_animation();
            return Ok(());
        }
        let Some(scene) = self.scene.as_mut() else {
            return Ok(());
        };
        self.surface
            .render_frame(pass, scene, self.presentation.as_mut())
    }

    pub(crate) fn drain_events_up_to(
        &self,
        limit: usize,
    ) -> lotus_windows::window::InteractionEvents<SearchEvent> {
        self.surface.drain_events_up_to(limit)
    }

    pub(crate) fn has_pending_events(&self) -> bool {
        self.surface.has_pending_events() || self.input_work.ready() || self.files.ready()
    }

    pub(crate) fn apply_settings(
        &mut self,
        settings: &Rc<DockSettings>,
        changes: SettingsChanges,
        dock: &DockWindow,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.settings = Rc::clone(settings);
        if changes.appearance {
            self.surface.use_material(settings);
            self.theme = theme_for(settings);
        }
        if changes.icons {
            self.assets.reset();
        }
        if self.is_visible() {
            self.refresh_results(dock, graphics)?;
        }
        Ok(())
    }
}

const fn command_icon(command: CommandId) -> DockIcon {
    let asset = match command {
        CommandId::OpenFiles => EmbeddedIcon::Folder,
        CommandId::OpenSettings => EmbeddedIcon::Settings,
        CommandId::OpenNetworkConnections => EmbeddedIcon::Network,
        CommandId::OpenVolumeMixer => EmbeddedIcon::Mixer,
        CommandId::OpenNotificationArea => EmbeddedIcon::Tray,
        CommandId::ShowDesktop | CommandId::TaskManager => EmbeddedIcon::Desktop,
        CommandId::LockComputer => EmbeddedIcon::Lock,
        CommandId::RestartComputer => EmbeddedIcon::Restart,
        CommandId::ShutDownComputer => EmbeddedIcon::Power,
        CommandId::SignOut => EmbeddedIcon::SignOut,
        CommandId::QuitLotus => EmbeddedIcon::Dismiss,
    };
    DockIcon::Embedded(asset)
}
