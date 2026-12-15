//! Resolve application overrides once for a scene. Pointer and keyboard navigation
//! reuse the same title and icon sources until the window snapshot changes.

use std::collections::BTreeMap;
use std::path::PathBuf;

use lotus_core::application::{
    ApplicationIdentity, ApplicationKey, ApplicationPresentationIcon,
    ApplicationResolution, WindowApplicationAssignments,
};
use lotus_core::settings::DockSettings;
use lotus_core::window::WindowInfo;

use crate::app::applications::ApplicationView;

pub(super) struct EntrySources<'a> {
    applications: &'a ApplicationView,
    settings: &'a DockSettings,
    names: BTreeMap<ApplicationKey, &'a str>,
}

pub(super) struct Entry {
    pub(super) title: String,
    pub(super) presentation_icon: Option<ApplicationPresentationIcon>,
    pub(super) custom_image_path: Option<PathBuf>,
}

impl<'a> EntrySources<'a> {
    pub(super) fn new(
        applications: &'a ApplicationView,
        settings: &'a DockSettings,
    ) -> Self {
        let mut names = BTreeMap::new();
        for (identifier, name) in &settings.application_name_overrides {
            let name = name.trim();
            if !name.is_empty()
                && let Some(key) = applications
                    .catalog()
                    .key_for_external_identifier(identifier)
            {
                // Several external aliases may resolve to one application.
                names.entry(key).or_insert(name);
            }
        }
        Self {
            applications,
            settings,
            names,
        }
    }

    pub(super) fn resolve(&self, window: &WindowInfo) -> Entry {
        let assignments = self.applications.assignments();
        let presentation = assignments.presentation_by_window.get(&window.key());
        let mut title =
            presentation.map_or("Application", |item| item.display_name.as_str());
        let mut custom_image_path = None;

        if !self.names.is_empty() || !self.settings.application_icon_overrides.is_empty() {
            let key = window_application_key(window, assignments);
            if let Some(name) = self.names.get(&key) {
                title = name;
            }
            if !self.settings.application_icon_overrides.is_empty() {
                let identity = window_override_identity(window, self.applications, &key);
                custom_image_path =
                    crate::app::icon_override::application_icon_path_for_identity(
                        self.settings,
                        &identity,
                    );
            }
        }
        Entry {
            title: title.to_owned(),
            presentation_icon: presentation.map(|item| item.icon.clone()),
            custom_image_path,
        }
    }
}

fn window_application_key(
    window: &WindowInfo,
    assignments: &WindowApplicationAssignments,
) -> ApplicationKey {
    match assignments.by_window.get(&window.key()) {
        Some(
            ApplicationResolution::Resolved { key, .. }
            | ApplicationResolution::Associated { key }
            | ApplicationResolution::Unregistered { key, .. },
        ) => key.clone(),
        Some(ApplicationResolution::Ambiguous { .. }) | None => {
            ApplicationKey::Ephemeral(window.key())
        }
    }
}

fn window_override_identity(
    window: &WindowInfo,
    applications: &ApplicationView,
    key: &ApplicationKey,
) -> ApplicationIdentity {
    if let Some(application) = applications
        .catalog()
        .application_index_for_key(key)
        .and_then(|index| applications.catalog().application(index))
    {
        return application.application_identity();
    }
    let stable_id = match key {
        ApplicationKey::Registered(value)
        | ApplicationKey::LaunchSignature(value)
        | ApplicationKey::ExecutablePath(value) => Some(value.as_str()),
        ApplicationKey::Ephemeral(_) => None,
    };
    ApplicationIdentity::from_path(
        window.application_facts.reliable_id(),
        stable_id,
        Some(&window.executable_path),
        std::iter::empty(),
    )
}
