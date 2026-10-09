use std::path::Path;

use super::{ApplicationEntry, ApplicationSource, InstalledLauncher, SearchCatalog};
use crate::application::{LaunchSpec, RegisteredApplication};
use crate::dock::DockItem;

const WINDOWS_SETTINGS_NAME: &str = "Windows Settings";
const WINDOWS_SETTINGS_TARGET: &str = "ms-settings:";

/// Combines dock pins with the launchers owned by installed applications.
pub fn compose_catalog(
    dock_items: &[DockItem],
    applications: &[RegisteredApplication],
    discovered_launchers: &[InstalledLauncher],
    hidden_executables: &[String],
) -> SearchCatalog {
    let dock_entry = |item: &DockItem| {
        let entry = ApplicationEntry::new(
            item.display_name.clone(),
            item.launch_target.clone(),
            Some(item.icon_source.clone()),
        )
        .with_arguments(item.arguments.as_deref())
        .with_source(ApplicationSource::Pinned);
        if let Some(identity) = &item.app_user_model_id {
            entry.with_app_user_model_id(identity)
        } else {
            entry
        }
    };
    let mut entries = dock_items
        .iter()
        .filter(|item| item.is_pinned)
        .map(dock_entry)
        .collect::<Vec<_>>();

    entries.extend(discovered_launchers.iter().filter_map(|launcher| {
        let application = applications.get(launcher.application_index)?;
        let mut entry = launcher.entry.clone();
        if entry.icon_source.starts_with(r"shell:AppsFolder\")
            && let Some(item) = dock_items
                .iter()
                .find(|item| item.display_name.eq_ignore_ascii_case(&entry.name))
        {
            entry.icon_source.clone_from(&item.executable_path);
        }
        entry = if matches_hidden_executable(application, &entry, hidden_executables) {
            entry.hidden_until_search()
        } else {
            entry
        };
        (!has_pinned_alias(application, launcher, dock_items)).then_some(entry)
    }));

    entries.push(ApplicationEntry::new(
        WINDOWS_SETTINGS_NAME,
        WINDOWS_SETTINGS_TARGET,
        Some(WINDOWS_SETTINGS_TARGET.into()),
    ));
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
        let Some(pinned) = LaunchSpec::new(&item.launch_target, item.arguments.as_deref())
        else {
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
