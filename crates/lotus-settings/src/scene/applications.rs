use lotus_core::application::{
    ApplicationIdentity, RegisteredApplication, is_shared_host_executable,
    normalized_executable_name,
};
use lotus_core::dock::DockItem;
use lotus_ui::icon::RasterIcon;

use super::{
    ApplicationIconOverride, DockSettings, SettingsApplicationRecord, SettingsControl,
    SettingsPage, SettingsScene,
};

impl SettingsApplicationRecord {
    pub fn from_registered(
        application: &RegisteredApplication,
        settings: &DockSettings,
    ) -> Self {
        Self {
            id: application.id.clone(),
            name: application.name.clone(),
            icon: None,
            app_user_model_id: application.app_user_model_id.clone(),
            match_executables: application.executable_aliases.clone(),
            customized: settings
                .application_icon_override_for(&application.application_identity())
                .is_some(),
            missing_icon: false,
        }
    }

    pub fn from_dock(item: &DockItem, settings: &DockSettings) -> Self {
        Self {
            id: item.id.clone(),
            name: item.display_name.clone(),
            icon: None,
            app_user_model_id: item.app_user_model_id.clone(),
            match_executables: normalized_executable_name(&item.executable_path)
                .filter(|name| !is_shared_host_executable(name))
                .into_iter()
                .collect(),
            customized: settings
                .application_icon_override_for(&item.application_identity())
                .is_some(),
            missing_icon: false,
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

impl SettingsScene {
    pub fn applications(&self) -> &[SettingsApplicationRecord] {
        &self.applications
    }

    pub fn selected_application(&self) -> Option<&SettingsApplicationRecord> {
        self.selected_application
            .and_then(|index| self.applications.get(index))
    }

    pub fn application_preview_ids(&self) -> Vec<String> {
        if self.page != SettingsPage::Apps {
            return Vec::new();
        }
        let layout = self.layout();
        let mut ids = layout
            .controls
            .iter()
            .filter(|entry| layout.content_intersects_viewport(entry.bounds))
            .filter_map(|entry| match entry.control {
                SettingsControl::ApplicationRow(index) => self.applications.get(index),
                _ => None,
            })
            .map(|application| application.id.clone())
            .collect::<Vec<_>>();
        if let Some(selected) = self.selected_application()
            && !ids.iter().any(|id| id.eq_ignore_ascii_case(&selected.id))
        {
            ids.push(selected.id.clone());
        }
        ids
    }

    /// Row rasters share ownership with hydration caches; evict both owners.
    pub fn retain_application_icons(&mut self, ids: &[String]) -> bool {
        let mut changed = false;
        for application in &mut self.applications {
            if !ids
                .iter()
                .any(|id| id.eq_ignore_ascii_case(&application.id))
            {
                changed |= application.icon.take().is_some();
            }
        }
        changed
    }

    pub fn application_actions_visible(&self, index: usize) -> bool {
        matches!(
            self.hovered,
            Some(
                SettingsControl::ApplicationRow(candidate)
                    | SettingsControl::ChooseApplicationIcon(candidate)
                    | SettingsControl::ResetApplicationIcon(candidate)
            ) if candidate == index
        ) || matches!(
            self.focused,
            Some(
                SettingsControl::ApplicationRow(candidate)
                    | SettingsControl::ChooseApplicationIcon(candidate)
                    | SettingsControl::ResetApplicationIcon(candidate)
            ) if candidate == index
        )
    }

    pub fn set_applications(
        &mut self,
        applications: Vec<SettingsApplicationRecord>,
    ) -> bool {
        if self.applications == applications {
            return false;
        }
        let hovered = self.hovered;
        let hovered_bounds = hovered
            .filter(|control| application_control_index(*control).is_some())
            .and_then(|control| self.layout().bounds(control));
        let previous = std::mem::replace(&mut self.applications, applications);
        self.refresh_application_filter();
        self.selected_application = self.selected_application.and_then(|index| {
            let id = &previous.get(index)?.id;
            self.application_index(id)
                .filter(|index| self.filtered_application_indices.contains(index))
        });
        self.focused = self.remap_application_control(self.focused, &previous);
        self.focus_before_update_prompt =
            self.remap_application_control(self.focus_before_update_prompt, &previous);
        self.scroll_offset_dip =
            self.scroll_offset_dip.min(self.maximum_scroll_offset_dip());
        if self.page == SettingsPage::Apps
            && self
                .focused
                .is_some_and(|control| application_control_index(control).is_some())
        {
            self.reveal_focused_control();
        }
        self.hovered =
            self.remap_application_control(hovered, &previous)
                .filter(|control| {
                    if hovered.and_then(application_control_index).is_none() {
                        return true;
                    }
                    Some(*control) == hovered
                        && hovered_bounds.is_some()
                        && self.layout().bounds(*control) == hovered_bounds
                });
        true
    }

    pub fn set_application_query(&mut self, query: &str) -> bool {
        let query = query.to_owned();
        if self.application_query == query {
            return false;
        }
        self.application_query = query;
        self.refresh_application_filter();
        self.selected_application = None;
        self.scroll_offset_dip = 0;
        self.hovered = None;
        if self
            .focused
            .is_some_and(|control| application_control_index(control).is_some())
        {
            self.focused = Some(SettingsControl::ApplicationSearch);
        }
        if self.focus_before_update_prompt.is_some_and(|control| {
            application_control_index(control)
                .is_some_and(|index| !self.filtered_application_indices.contains(&index))
        }) {
            self.focus_before_update_prompt = Some(SettingsControl::ApplicationSearch);
        }
        true
    }

    fn refresh_application_filter(&mut self) {
        let query = self.application_query.trim().to_lowercase();
        self.filtered_application_indices = self
            .applications
            .iter()
            .enumerate()
            .filter(|(_, application)| {
                query.is_empty() || application.name.to_lowercase().contains(&query)
            })
            .map(|(index, _)| index)
            .collect();
    }

    pub fn application_query(&self) -> &str {
        &self.application_query
    }

    pub fn merge_application_icon_overrides(
        &self,
        current: &DockSettings,
    ) -> Vec<ApplicationIconOverride> {
        self.draft.merged_application_icon_overrides(current)
    }

    pub fn reconcile_application_icon_overrides(&mut self, current: &DockSettings) {
        self.draft.reconcile_application_icon_overrides(current);
    }

    pub fn select_application(&mut self, index: usize) -> bool {
        if !self.filtered_application_indices.contains(&index)
            || self.selected_application == Some(index)
        {
            return false;
        }
        self.selected_application = Some(index);
        true
    }

    pub fn set_application_icon(&mut self, id: &str, icon: RasterIcon) -> bool {
        let Some(application) = self
            .applications
            .iter_mut()
            .find(|application| application.id.eq_ignore_ascii_case(id))
        else {
            return false;
        };
        if application.icon.as_ref() == Some(&icon) {
            return false;
        }
        application.icon = Some(icon);
        true
    }

    pub fn open_application_manager(&mut self, id: &str) -> bool {
        let Some(index) = self.application_index(id) else {
            return false;
        };
        self.page = SettingsPage::Apps;
        self.application_query.clear();
        self.refresh_application_filter();
        self.selected_application = Some(index);
        self.scroll_offset_dip = 0;
        self.focused = Some(SettingsControl::ApplicationRow(index));
        self.hovered = None;
        self.reveal_focused_control();
        true
    }

    fn application_index(&self, id: &str) -> Option<usize> {
        self.applications
            .iter()
            .position(|application| application.id.eq_ignore_ascii_case(id))
    }

    fn remap_application_control(
        &self,
        control: Option<SettingsControl>,
        previous: &[SettingsApplicationRecord],
    ) -> Option<SettingsControl> {
        let control = control?;
        let Some(previous_index) = application_control_index(control) else {
            return Some(control);
        };
        let index = previous
            .get(previous_index)
            .and_then(|application| self.application_index(&application.id))
            .filter(|index| self.filtered_application_indices.contains(index));
        let Some(index) = index else {
            return Some(SettingsControl::ApplicationSearch);
        };
        Some(match control {
            SettingsControl::ApplicationRow(_) => SettingsControl::ApplicationRow(index),
            SettingsControl::ChooseApplicationIcon(_) => {
                SettingsControl::ChooseApplicationIcon(index)
            }
            SettingsControl::ResetApplicationIcon(_)
                if self.applications[index].customized =>
            {
                SettingsControl::ResetApplicationIcon(index)
            }
            SettingsControl::ResetApplicationIcon(_) => {
                SettingsControl::ApplicationRow(index)
            }
            _ => control,
        })
    }
}

fn application_control_index(control: SettingsControl) -> Option<usize> {
    match control {
        SettingsControl::ApplicationRow(index)
        | SettingsControl::ChooseApplicationIcon(index)
        | SettingsControl::ResetApplicationIcon(index) => Some(index),
        _ => None,
    }
}
