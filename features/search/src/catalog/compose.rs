use std::path::Path;

use lotus_core::application::{
    ApplicationEntry, ApplicationSource, InstalledLauncher, RegisteredApplication,
};
use lotus_core::dock::DockItem;

use super::SearchCatalog;

pub(super) const WINDOWS_SETTINGS_NAME: &str = "Windows Settings";
const WINDOWS_SETTINGS_TARGET: &str = "ms-settings:";

pub(super) fn is_windows_settings(entry: &ApplicationEntry) -> bool {
    const SETTINGS_ID: &str = "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
    entry.arguments.is_none()
        && entry
            .app_user_model_id
            .as_deref()
            .is_some_and(|id| id.eq_ignore_ascii_case(SETTINGS_ID))
}

/// Combines dock pins with the launchers owned by installed applications.
pub fn compose_catalog(
    dock_items: &[DockItem],
    applications: &[RegisteredApplication],
    discovered_launchers: &[InstalledLauncher],
    hidden_executables: &[String],
) -> SearchCatalog {
    let dock_entry = |item: &DockItem| {
        let launch = item.launch.as_ref()?;
        let entry = ApplicationEntry::new(
            item.display_name.clone(),
            launch.target.clone(),
            Some(item.icon_source.clone()),
        )
        .with_arguments(launch.arguments.as_deref())
        .with_source(ApplicationSource::Pinned);
        Some(if let Some(identity) = &item.app_user_model_id {
            entry.with_app_user_model_id(identity)
        } else {
            entry
        })
    };
    let mut entries = dock_items
        .iter()
        .filter(|item| item.is_pinned)
        .filter_map(dock_entry)
        .collect::<Vec<_>>();

    entries.extend(discovered_launchers.iter().filter_map(|launcher| {
        let application = applications.get(launcher.application_index)?;
        // Same-named windows can belong to unrelated apps or a shared host.
        // Use the launcher's own shell icon even while the app is running.
        let entry = launcher.entry.clone();
        let entry = if matches_hidden_executable(application, &entry, hidden_executables) {
            entry.hidden_until_search()
        } else {
            entry
        };
        (!has_pinned_alias(application, launcher, dock_items)).then_some(entry)
    }));

    if !entries.iter().any(is_windows_settings) {
        entries.push(ApplicationEntry::new(
            WINDOWS_SETTINGS_NAME,
            WINDOWS_SETTINGS_TARGET,
            Some(WINDOWS_SETTINGS_TARGET.into()),
        ));
    }
    SearchCatalog::new(entries)
}

fn has_pinned_alias(
    application: &RegisteredApplication,
    launcher: &InstalledLauncher,
    dock_items: &[DockItem],
) -> bool {
    dock_items.iter().filter(|item| item.is_pinned).any(|item| {
        if item.application_key != application.key {
            return false;
        }
        let Some(pinned) = item.launch.as_ref() else {
            return false;
        };
        let signature = pinned.signature();
        launcher
            .launch_aliases
            .iter()
            .any(|launch| launch.signature() == signature)
    })
}

fn matches_hidden_executable(
    application: &RegisteredApplication,
    entry: &ApplicationEntry,
    hidden_executables: &[String],
) -> bool {
    let identity = application.application_identity();
    hidden_executables.iter().any(|hidden| {
        let matches_path = [entry.launch_target.as_str(), entry.icon_source.as_str()]
            .into_iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(hidden));
        matches_path
            || identity.has_executable_alias(hidden)
            || hidden
                .rsplit(['\\', '/'])
                .next()
                .and_then(|filename| Path::new(filename).file_stem())
                .and_then(|name| name.to_str())
                .is_some_and(|name| entry.name.eq_ignore_ascii_case(name))
    })
}
