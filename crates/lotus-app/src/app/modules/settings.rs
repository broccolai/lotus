use lotus_core::dock::DockItem;
use lotus_core::settings::{ApplicationIconOverride, DockSettings};
use lotus_settings::scene::{SettingsApplicationRecord, SettingsSubmission};
use lotus_windows::WindowHandle;
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::SettingsEvent;

use super::ModuleHost;
use crate::app::AppError;
use crate::app::dock::DockRuntime;
use crate::app::settings::{
    ApplicationIconOutcome, ApplicationPreviewRefresh, ColorOutcome, ColorTarget,
    SettingsCommand, application_records,
};

impl ModuleHost {
    pub(in crate::app) fn open_settings(
        &mut self,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.settings.open(dock_model.settings(), graphics)?;
        self.refresh_open_application_manager(dock_model.items());
        Ok(())
    }

    pub(in crate::app) fn open_settings_without_refresh(
        &mut self,
        applied: &DockSettings,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.settings.open(applied, graphics)
    }

    pub(in crate::app) fn open_onboarding(
        &mut self,
        applied: &DockSettings,
        required: bool,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.settings.open_onboarding(applied, required, graphics)
    }

    pub(in crate::app) fn open_application_icon_manager(
        &mut self,
        dock_model: &mut DockRuntime,
        source_index: usize,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let Some(record) = application_icon_manager_record(dock_model, source_index) else {
            return Ok(());
        };
        let identity = record.id.clone();
        let application_catalog = self.applications.snapshot();
        let mut applications = application_records(
            &application_catalog,
            dock_model.items(),
            dock_model.settings(),
        );
        if !applications
            .iter()
            .any(|application| application.id == identity)
        {
            applications.push(record);
        }

        self.settings.open(dock_model.settings(), graphics)?;
        self.settings.set_applications(applications);
        self.settings.open_application_manager(&identity);
        self.hydrate_application_previews(dock_model.items());
        self.settings.invalidate();
        Ok(())
    }

    pub(in crate::app) fn hide_settings(&mut self) {
        self.settings.hide();
    }

    pub(in crate::app) fn settings_owner(&self) -> WindowHandle {
        self.settings.owner()
    }

    pub(in crate::app) fn settings_owns_window(&self, window: WindowHandle) -> bool {
        self.settings.owner() == window
    }

    pub(in crate::app) fn settings_on_apps_page(&self) -> bool {
        self.settings.page_is_apps()
    }

    pub(in crate::app) fn application_catalog_is_empty(&self) -> bool {
        self.settings.applications_are_empty()
    }

    pub(in crate::app) fn reset_application_icon_override(&mut self, id: &str) {
        self.settings.reset_application_icon_override(id);
    }

    pub(in crate::app) fn merge_application_icon_overrides(
        &self,
        current: &DockSettings,
    ) -> Vec<ApplicationIconOverride> {
        self.settings.merged_application_icon_overrides(current)
    }

    pub(in crate::app) fn settings_submission(&self) -> SettingsSubmission {
        self.settings.submission()
    }

    pub(in crate::app) fn complete_settings_save(
        &mut self,
        submitted: &SettingsSubmission,
        applied: DockSettings,
        requires_restart: bool,
    ) -> bool {
        self.settings
            .complete_save(submitted, applied, requires_restart)
    }

    pub(in crate::app) fn apply_material_to_settings_window(
        &mut self,
        applied: &DockSettings,
    ) {
        self.settings.apply_material(applied);
    }

    pub(in crate::app) fn onboarding_required_for_close(&self) -> bool {
        self.settings.onboarding_active()
    }

    pub(in crate::app) fn end_onboarding(&mut self) {
        self.settings.end_onboarding();
    }

    pub(in crate::app) fn clear_icon_caches(&mut self) {
        self.settings.clear_icon_caches();
    }

    pub(in crate::app) fn choose_settings_color(
        &mut self,
        target: ColorTarget,
    ) -> ColorOutcome {
        self.settings.choose_color(target)
    }

    pub(in crate::app) fn open_settings_font_picker(&mut self) {
        self.settings.open_font_picker();
    }

    pub(in crate::app) fn choose_settings_mascot_image(
        &mut self,
        settings_directory: &std::path::Path,
    ) {
        let _ = self.settings.choose_mascot_image(settings_directory);
    }

    pub(in crate::app) fn choose_settings_application_icon(
        &mut self,
        id: &str,
        settings_directory: &std::path::Path,
    ) -> ApplicationIconOutcome {
        self.settings
            .choose_application_icon(id, settings_directory)
    }

    pub(in crate::app) fn start_update_check(
        &mut self,
    ) -> Result<bool, lotus_windows::update::UpdateStartError> {
        self.settings.start_update_check()
    }

    pub(in crate::app) fn drain_update_results(
        &self,
    ) -> Vec<lotus_windows::update::UpdateResult> {
        self.settings.drain_update_results()
    }

    pub(in crate::app) fn start_update_download(
        &mut self,
        release: lotus_windows::update::Release,
    ) -> Result<bool, lotus_windows::update::UpdateStartError> {
        self.settings.start_update_download(release)
    }

    pub(in crate::app) fn offer_update(
        &mut self,
        release: lotus_windows::update::Release,
        installed: bool,
    ) -> bool {
        self.settings.offer_update(release, installed)
    }

    pub(in crate::app) fn take_update_offer(
        &mut self,
    ) -> Option<lotus_windows::update::Release> {
        self.settings.take_update_offer()
    }

    pub(in crate::app) fn pending_update_page_url(&self) -> Option<&str> {
        self.settings.pending_update_page_url()
    }

    pub(in crate::app) fn cancel_update_offer(&mut self) {
        self.settings.cancel_update_offer();
    }

    pub(in crate::app) fn reset_update_activity(&mut self) {
        self.settings
            .set_update_activity(lotus_settings::scene::SettingsUpdateActivity::Idle);
        self.settings.invalidate();
    }

    pub(in crate::app) fn invalidate_settings(&mut self) {
        self.settings.invalidate();
    }

    pub(in crate::app) fn drain_settings_events_up_to(
        &mut self,
        limit: usize,
    ) -> Vec<SettingsEvent> {
        self.settings.drain_events_up_to(limit)
    }

    pub(in crate::app) fn handle_settings_event(
        &mut self,
        event: SettingsEvent,
        graphics: &mut DeviceState,
        dock_items: &[DockItem],
    ) -> Result<Option<SettingsCommand>, AppError> {
        let interaction = self.settings.handle_event(event, graphics)?;
        match interaction.previews {
            ApplicationPreviewRefresh::None => {}
            ApplicationPreviewRefresh::Reload => {
                self.refresh_application_records(dock_items);
                self.settings.invalidate();
            }
            ApplicationPreviewRefresh::Hydrate => {
                let application_catalog = self.applications.snapshot();
                self.settings
                    .hydrate_application_previews(&application_catalog, dock_items);
                self.settings.invalidate();
            }
        }
        Ok(interaction.command)
    }

    pub(in crate::app) fn paste_settings_query(
        &mut self,
        clipboard: &str,
        dock_items: &[DockItem],
    ) {
        if self.settings.paste_query(clipboard) && self.settings.page_is_apps() {
            let application_catalog = self.applications.snapshot();
            self.settings
                .hydrate_application_previews(&application_catalog, dock_items);
        }
    }

    pub(in crate::app) fn has_pending_settings_events(&self) -> bool {
        self.settings.has_pending_events()
    }

    pub(in crate::app) fn refresh_application_manager(&mut self, dock_items: &[DockItem]) {
        self.refresh_application_records(dock_items);
        self.settings.invalidate();
    }

    pub(in crate::app) fn refresh_open_application_manager(
        &mut self,
        dock_items: &[DockItem],
    ) {
        let visible_on_apps_page =
            self.settings.is_visible() && self.settings.page_is_apps();

        if !visible_on_apps_page {
            return;
        }

        self.refresh_application_records(dock_items);
        self.settings.invalidate();
    }

    pub(in crate::app) fn hydrate_application_previews(&mut self, dock_items: &[DockItem]) {
        let application_catalog = self.applications.snapshot();
        self.settings
            .hydrate_application_previews(&application_catalog, dock_items);
    }

    fn refresh_application_records(&mut self, dock_items: &[DockItem]) {
        let settings = self.settings.draft().clone();
        let application_catalog = self.applications.snapshot();
        let applications = application_records(&application_catalog, dock_items, &settings);

        self.settings.set_applications(applications);
        self.settings
            .hydrate_application_previews(&application_catalog, dock_items);
    }
}

fn application_icon_manager_record(
    dock_model: &mut DockRuntime,
    source_index: usize,
) -> Option<SettingsApplicationRecord> {
    let icon = dock_model.application_icon_preview(source_index);
    let item = dock_model.item(source_index)?;
    let custom = dock_model
        .settings()
        .application_icon_override_for(&item.application_identity());
    let id = custom.map_or_else(|| item.id.clone(), |override_| override_.id.clone());
    Some(SettingsApplicationRecord {
        id: id.clone(),
        name: item.display_name.clone(),
        icon,
        app_user_model_id: item.app_user_model_id.clone(),
        match_executables: std::path::Path::new(&item.executable_path)
            .file_name()
            .and_then(|name| name.to_str().map(str::to_owned))
            .into_iter()
            .collect(),
        customized: custom.is_some(),
        missing_icon: false,
    })
}
