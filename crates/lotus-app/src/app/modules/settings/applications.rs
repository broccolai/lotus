use lotus_core::application::{
    ApplicationIdentity, RegisteredApplication, is_shared_host_executable,
    normalized_executable_name,
};
use lotus_core::dock::DockItem;
use lotus_core::settings::DockSettings;
use lotus_windows::search_catalog::ApplicationCatalogSnapshot;

#[derive(Clone, Debug)]
pub struct SettingsApplicationRecord {
    pub id: String,
    pub name: String,
    pub app_user_model_id: Option<String>,
    pub match_executables: Vec<String>,
    pub customized: bool,
}
impl SettingsApplicationRecord {
    pub fn from_registered(
        application: &RegisteredApplication,
        settings: &DockSettings,
    ) -> Self {
        Self {
            id: application.id.clone(),
            name: application.name.clone(),
            app_user_model_id: application.app_user_model_id.clone(),
            match_executables: application.executable_aliases.clone(),
            customized: settings
                .application_icon_override_for(&application.application_identity())
                .is_some(),
        }
    }

    pub fn from_dock(item: &DockItem, settings: &DockSettings) -> Self {
        Self {
            id: item.id.clone(),
            name: item.display_name.clone(),
            app_user_model_id: item.app_user_model_id.clone(),
            match_executables: normalized_executable_name(&item.executable_path)
                .filter(|name| !is_shared_host_executable(name))
                .into_iter()
                .collect(),
            customized: settings
                .application_icon_override_for(&item.application_identity())
                .is_some(),
        }
    }

    pub fn application_identity(&self) -> ApplicationIdentity {
        ApplicationIdentity::new(
            self.app_user_model_id.as_deref(),
            Some(&self.id),
            None,
            self.match_executables.iter().map(String::as_str),
        )
    }
}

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
