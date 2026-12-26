pub(crate) mod activation;
pub(crate) mod icon_override;
pub(crate) mod launch;
mod refresh;

use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

use lotus_core::application::{
    ApplicationAssociations, ApplicationCatalogSnapshot, ApplicationPresentationIcon,
    ApplicationResolution, PinnedApplicationAssignment, WindowApplicationAssignments,
};
use lotus_core::dock::DockItem;
use lotus_core::settings::DockSettings;
use lotus_core::window::WindowInfo;
use lotus_search::catalog::{SearchCatalog, compose_catalog};
use lotus_search::controller::CatalogRevision;
use lotus_windows::applications::catalog::{ApplicationResolver, SearchCatalogCache};
use lotus_windows::applications::window_tracker::WindowTracker;
use lotus_windows::assets::icon_hydrator::{
    DockIconClient, HydratedDockIcon, HydratedLauncherIcon, HydratedSettingsIcon,
    HydratedSwitcherIcon, IconHydrationResult, IconHydrator, IconHydratorError,
    LauncherIconClient, SettingsIconClient, SwitcherIconClient,
};

pub(super) struct ApplicationView {
    catalog: Arc<ApplicationCatalogSnapshot>,
    assignments: WindowApplicationAssignments,
    associations: ApplicationAssociations,
    binding_revision: u64,
}

impl ApplicationView {
    fn new(
        catalog: Arc<ApplicationCatalogSnapshot>,
        assignments: WindowApplicationAssignments,
        associations: ApplicationAssociations,
        binding_revision: u64,
    ) -> Self {
        Self {
            catalog,
            assignments,
            associations,
            binding_revision,
        }
    }

    pub(super) fn catalog(&self) -> &ApplicationCatalogSnapshot {
        &self.catalog
    }

    pub(super) fn assignments(&self) -> &WindowApplicationAssignments {
        &self.assignments
    }

    pub(super) const fn window_revision(&self) -> u64 {
        self.assignments.window_revision
    }

    pub(super) fn pinned_assignments(&self) -> &[PinnedApplicationAssignment] {
        &self.associations.pins
    }

    pub(super) const fn binding_revision(&self) -> u64 {
        self.binding_revision
    }
}

pub(super) struct ApplicationServices {
    catalog: SearchCatalogCache,
    icon_hydrator: IconHydrator,
    resolver: ApplicationResolver,
    view: Arc<ApplicationView>,
    // Title changes advance the tracker without changing the resolution snapshot.
    observed_window_revision: u64,
}

/// The installed entries and their generation must come from the same snapshot.
pub(super) struct LauncherCatalog<'a> {
    snapshot: Arc<ApplicationCatalogSnapshot>,
    items: &'a [DockItem],
    hidden: &'a [String],
}

impl LauncherCatalog<'_> {
    pub(super) fn revision(&self) -> CatalogRevision {
        CatalogRevision {
            generation: self.snapshot.generation,
            projection: self.projection(),
        }
    }

    pub(super) fn compose(self) -> SearchCatalog {
        compose_catalog(
            self.items,
            &self.snapshot.applications,
            &self.snapshot.launchers,
            self.hidden,
        )
    }

    fn projection(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        // Only pins contribute dock entries to compose_catalog.
        for item in self.items.iter().filter(|item| item.is_pinned) {
            item.application_key.hash(&mut hasher);
            item.display_name.hash(&mut hasher);
            item.launch.hash(&mut hasher);
            item.icon_source.hash(&mut hasher);
            item.app_user_model_id.hash(&mut hasher);
        }
        self.hidden.hash(&mut hasher);
        hasher.finish()
    }
}

pub(super) struct HydratedIconBatch {
    pub(super) launcher: Vec<HydratedLauncherIcon>,
    pub(super) switcher: Vec<HydratedSwitcherIcon>,
    pub(super) dock: Vec<HydratedDockIcon>,
    pub(super) settings: Vec<HydratedSettingsIcon>,
}

impl ApplicationServices {
    pub(super) fn new(
        tracker: &WindowTracker,
        settings: &DockSettings,
    ) -> Result<Self, IconHydratorError> {
        let windows = tracker.current_windows();
        let window_revision = tracker.window_revision();
        let icon_hydrator = IconHydrator::start()?;
        let catalog = SearchCatalogCache::new();
        let snapshot = catalog.snapshot();
        let associations =
            ApplicationAssociations::from_pins(&settings.pinned_apps, &snapshot);
        let mut resolver = ApplicationResolver::default();
        let assignments =
            resolver.resolve_all(windows, &snapshot, &associations, window_revision);
        let view = Arc::new(ApplicationView::new(snapshot, assignments, associations, 0));

        Ok(Self {
            catalog,
            icon_hydrator,
            resolver,
            view,
            observed_window_revision: window_revision,
        })
    }

    pub(super) fn dock_icon_client(&self) -> DockIconClient {
        self.icon_hydrator.dock_client()
    }

    pub(super) fn launcher_icon_client(&self) -> LauncherIconClient {
        self.icon_hydrator.launcher_client()
    }

    pub(super) fn switcher_icon_client(&self) -> SwitcherIconClient {
        self.icon_hydrator.switcher_client()
    }

    pub(super) fn settings_icon_client(&self) -> SettingsIconClient {
        self.icon_hydrator.settings_client()
    }

    pub(super) fn refresh_launcher_catalog_if_stale(&self) {
        let _ = self.catalog.refresh_if_stale(Duration::from_mins(5));
    }

    pub(super) fn launcher_catalog<'a>(
        &self,
        items: &'a [DockItem],
        hidden: &'a [String],
    ) -> LauncherCatalog<'a> {
        LauncherCatalog {
            // Pair pins with the published view even if a worker just finished.
            snapshot: self.snapshot(),
            items,
            hidden,
        }
    }

    pub(super) fn snapshot(&self) -> Arc<ApplicationCatalogSnapshot> {
        Arc::clone(&self.view.catalog)
    }

    pub(super) fn view(&self) -> Arc<ApplicationView> {
        Arc::clone(&self.view)
    }

    pub(super) fn accept_title_changes(
        &mut self,
        previous: &[WindowInfo],
        previous_revision: u64,
        tracker: &WindowTracker,
    ) -> bool {
        if self.observed_window_revision != previous_revision
            || !Arc::ptr_eq(&self.catalog.snapshot(), &self.view.catalog)
            || !registered_titles_only(
                previous,
                tracker.current_windows(),
                self.view.assignments(),
            )
        {
            return false;
        }
        self.observed_window_revision = tracker.window_revision();
        true
    }

    pub(super) fn reconcile_view(
        &mut self,
        tracker: &WindowTracker,
        settings: &DockSettings,
    ) -> Arc<ApplicationView> {
        let windows = tracker.current_windows();
        let window_revision = tracker.window_revision();
        let catalog = self.catalog.snapshot();
        let associations =
            ApplicationAssociations::from_pins(&settings.pinned_apps, &catalog);
        let bindings_changed = associations != self.view.associations;
        if Arc::ptr_eq(&catalog, &self.view.catalog)
            && self.observed_window_revision == window_revision
            && !bindings_changed
        {
            return self.view();
        }
        let binding_revision = self
            .view
            .binding_revision
            .wrapping_add(u64::from(bindings_changed));
        let assignments =
            self.resolver
                .resolve_all(windows, &catalog, &associations, window_revision);
        self.view = Arc::new(ApplicationView::new(
            catalog,
            assignments,
            associations,
            binding_revision,
        ));
        self.observed_window_revision = window_revision;
        self.view()
    }

    pub(super) fn drain_hydrated_icons(&self) -> HydratedIconBatch {
        let mut batch = HydratedIconBatch {
            launcher: Vec::new(),
            switcher: Vec::new(),
            dock: Vec::new(),
            settings: Vec::new(),
        };

        for result in self.icon_hydrator.drain() {
            match result {
                IconHydrationResult::Launcher(result) => batch.launcher.push(result),
                IconHydrationResult::Switcher(result) => batch.switcher.push(result),
                IconHydrationResult::Dock(result) => batch.dock.push(result),
                IconHydrationResult::Settings(result) => batch.settings.push(result),
            }
        }

        batch
    }
}

fn registered_titles_only(
    previous: &[WindowInfo],
    current: &[WindowInfo],
    assignments: &WindowApplicationAssignments,
) -> bool {
    if previous.len() != current.len() || assignments.by_window.len() != previous.len() {
        return false;
    }
    let mut changed = false;
    for (old, new) in previous.iter().zip(current) {
        if old.key() != new.key()
            || old.display_origin != new.display_origin
            || old.taskbar_suppressed != new.taskbar_suppressed
            || old.executable_path != new.executable_path
            || old.application_facts != new.application_facts
        {
            return false;
        }
        if old.title != new.title {
            // The resolver uses a catalog source only for verified registered
            // presentations. Native fallbacks can derive their name from title.
            if !matches!(
                assignments.by_window.get(&new.key()),
                Some(
                    ApplicationResolution::Resolved { .. }
                        | ApplicationResolution::Associated { .. }
                )
            ) || !assignments
                .presentation_by_window
                .get(&new.key())
                .is_some_and(|presentation| {
                    matches!(presentation.icon, ApplicationPresentationIcon::Source(_))
                })
            {
                return false;
            }
            changed = true;
        }
    }
    changed
}
