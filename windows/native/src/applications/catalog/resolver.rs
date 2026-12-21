use std::collections::HashMap;
use std::time::Instant;

use lotus_core::application::{
    ApplicationAssociations, ApplicationCatalogSnapshot, ApplicationPresentation,
    ApplicationPresentationIcon, ApplicationResolution, LaunchSpec, PinEligibility,
    RegisteredApplication, WindowApplicationAssignments, WindowApplicationFacts,
    application_provider_keys, normalized_path, normalized_value,
};
use lotus_core::window::{TrackedWindowKey, WindowInfo};

use crate::applications::launch::command_line_parameters;
use crate::diagnostics::responsiveness::METRICS;

#[derive(Default)]
pub struct ApplicationResolver {
    cache: HashMap<TrackedWindowKey, CachedResolution>,
    associations: ApplicationAssociations,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationResolutionExplanation {
    pub tracked_key: TrackedWindowKey,
    pub executable: String,
    pub window_app_user_model_id: Option<String>,
    pub process_app_user_model_id: Option<String>,
    pub relaunch_signature: Option<String>,
    pub provider_keys: Vec<String>,
    pub selected_application: Option<String>,
    pub resolution: ApplicationResolution,
}

#[derive(Clone)]
struct CachedResolution {
    generation: u64,
    fingerprint: WindowIdentityFingerprint,
    resolution: ApplicationResolution,
}

#[derive(Clone, Eq, PartialEq)]
struct WindowIdentityFingerprint {
    registered_id: Option<String>,
    relaunch: Option<LaunchSpec>,
    executable: Option<String>,
}

impl ApplicationResolver {
    #[must_use]
    pub fn resolve_all(
        &mut self,
        windows: &[WindowInfo],
        catalog: &ApplicationCatalogSnapshot,
        associations: &ApplicationAssociations,
        window_revision: u64,
    ) -> WindowApplicationAssignments {
        let started = Instant::now();
        if self.associations != *associations {
            self.cache.clear();
            self.associations.clone_from(associations);
        }
        let mut by_window = HashMap::with_capacity(windows.len());
        let mut pin_eligibility_by_window = HashMap::with_capacity(windows.len());
        let mut launcher_by_window = HashMap::new();
        let mut presentation_by_window = HashMap::with_capacity(windows.len());
        for window in windows {
            let key = window.key();
            let fingerprint = WindowIdentityFingerprint::from_window(window);
            let cached = self
                .cache
                .get(&key)
                .filter(|cached| {
                    cached.generation == catalog.generation
                        && cached.fingerprint == fingerprint
                })
                .map(|cached| cached.resolution.clone());
            let was_cached = cached.is_some();
            let resolution = cached.unwrap_or_else(|| {
                let resolution = catalog.resolve_window(window, associations, || {
                    provider_keys(
                        &window.application_facts,
                        &window.executable_path.to_string_lossy(),
                    )
                });
                self.cache.insert(
                    key,
                    CachedResolution {
                        generation: catalog.generation,
                        fingerprint,
                        resolution: resolution.clone(),
                    },
                );
                resolution
            });
            if let ApplicationResolution::Resolved {
                registered_index, ..
            } = &resolution
                && let Some(spec) = &window.application_facts.relaunch
                && let Some(entry) = catalog.launcher_for(*registered_index, spec)
            {
                launcher_by_window.insert(key, entry.clone());
            }
            let presentation = application_presentation(window, &resolution, catalog);
            METRICS.record_application_resolution(was_cached, &resolution);
            by_window.insert(key, resolution);
            pin_eligibility_by_window.insert(
                key,
                if window.application_facts.prevent_pinning {
                    PinEligibility::Prevented
                } else {
                    PinEligibility::Allowed
                },
            );
            presentation_by_window.insert(key, presentation);
        }
        self.cache.retain(|key, _| by_window.contains_key(key));
        METRICS.record_application_resolution_batch(started.elapsed());
        WindowApplicationAssignments {
            catalog_generation: catalog.generation,
            window_revision,
            by_window,
            pin_eligibility_by_window,
            launcher_by_window,
            presentation_by_window,
        }
    }

    #[must_use]
    pub fn explain_window(
        window: &WindowInfo,
        catalog: &ApplicationCatalogSnapshot,
        associations: &ApplicationAssociations,
    ) -> ApplicationResolutionExplanation {
        let resolution = catalog.resolve_window(window, associations, || {
            provider_keys(
                &window.application_facts,
                &window.executable_path.to_string_lossy(),
            )
        });
        let selected_application = registered_presentation(&resolution, catalog)
            .map(|application| application.name.clone());
        ApplicationResolutionExplanation {
            tracked_key: window.key(),
            executable: window.executable_path.to_string_lossy().into_owned(),
            window_app_user_model_id: window
                .application_facts
                .window_app_user_model_id
                .clone(),
            process_app_user_model_id: window
                .application_facts
                .process_app_user_model_id
                .clone(),
            relaunch_signature: window
                .application_facts
                .relaunch
                .as_ref()
                .map(LaunchSpec::signature),
            provider_keys: provider_keys(
                &window.application_facts,
                &window.executable_path.to_string_lossy(),
            ),
            selected_application,
            resolution,
        }
    }
}

fn application_presentation(
    window: &WindowInfo,
    resolution: &ApplicationResolution,
    catalog: &ApplicationCatalogSnapshot,
) -> ApplicationPresentation {
    if let Some(application) = registered_presentation(resolution, catalog) {
        return ApplicationPresentation {
            display_name: application.name.clone(),
            icon: ApplicationPresentationIcon::Source(application.icon_source.clone()),
        };
    }

    ApplicationPresentation::from_window(window)
}

fn registered_presentation<'a>(
    resolution: &ApplicationResolution,
    catalog: &'a ApplicationCatalogSnapshot,
) -> Option<&'a RegisteredApplication> {
    match resolution {
        ApplicationResolution::Resolved {
            registered_index,
            key,
            ..
        } => catalog
            .application(*registered_index)
            .filter(|app| app.key == *key),
        ApplicationResolution::Associated { key } => catalog.application_for_key(key),
        ApplicationResolution::Ambiguous { .. }
        | ApplicationResolution::Unregistered { .. } => None,
    }
}

impl WindowIdentityFingerprint {
    fn from_window(window: &WindowInfo) -> Self {
        let facts = &window.application_facts;
        Self {
            registered_id: facts.reliable_id().and_then(normalized_value),
            relaunch: facts.relaunch.clone(),
            executable: normalized_path(&window.executable_path.to_string_lossy()),
        }
    }
}

fn provider_keys(facts: &WindowApplicationFacts, executable: &str) -> Vec<String> {
    let arguments = facts
        .relaunch
        .as_ref()
        .and_then(|launch| launch.arguments.as_deref())
        .map(command_line_parameters)
        .unwrap_or_default();
    application_provider_keys(facts.reliable_id(), Some(executable), &arguments)
}
