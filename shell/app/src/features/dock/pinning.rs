use lotus_core::application::is_shared_host_executable;
use lotus_core::dock::DockItem;
use lotus_core::settings::PreparedSettings;
use lotus_core::window::TrackedWindowKey;
use lotus_dock::model::PinMetadata;

use crate::features::dock::DockRuntime;

impl DockRuntime {
    pub(crate) fn prepare_pinned(
        &self,
        source_index: usize,
        pinned: bool,
    ) -> Option<PreparedSettings> {
        let item = self.item(source_index)?;
        if item.is_pinned == pinned || (pinned && !item.pin_eligible) {
            return None;
        }
        let metadata = if !pinned {
            None
        } else if let Some(source) = item.pin_source {
            Some(self.window_pin_metadata(item, source)?)
        } else {
            let application = self.registered_application_for_item(item)?;
            let match_executables = self
                .applications
                .catalog()
                .safe_executable_aliases(&application);
            Some(PinMetadata {
                id: application.id,
                name: item.display_name.clone(),
                icon_source: Some(item.icon_source.clone()),
                app_user_model_id: application.app_user_model_id,
                match_executables,
            })
        };
        self.model
            .prepare_pinned(&self.settings, source_index, pinned, metadata)
    }

    fn window_pin_metadata(
        &self,
        item: &DockItem,
        source: TrackedWindowKey,
    ) -> Option<PinMetadata> {
        let assignments = self.applications.assignments();
        if !assignments.can_pin(source) {
            return None;
        }
        let window = item.windows.iter().find(|window| window.key() == source)?;
        let executable_path = window.executable_path.to_string_lossy();
        let presentation = assignments.presentation_by_window.get(&source)?;
        let match_executables = (!is_shared_host_executable(&executable_path))
            .then(|| {
                window
                    .executable_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .flatten()
            .into_iter()
            .collect();

        Some(PinMetadata {
            id: item.id.clone(),
            name: presentation.display_name.clone(),
            icon_source: Some(presentation.icon.fallback_path().to_owned()),
            app_user_model_id: window.application_facts.reliable_id().map(str::to_owned),
            match_executables,
        })
    }
}
