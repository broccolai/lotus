use lotus_core::application::{
    LaunchSpec, PinnedApplicationAssignment, RegisteredApplication,
    WindowApplicationAssignments,
};
use lotus_core::dock::DockItem;
use lotus_core::settings::{DockSettings, PinnedApp, PreparedSettings};
use lotus_core::window::WindowInfo;

pub fn source_index_for_identity(items: &[DockItem], identity: &str) -> Option<usize> {
    items
        .iter()
        .position(|item| item.id.eq_ignore_ascii_case(identity))
}

#[derive(Default)]
pub struct DockModel {
    // Tracker refreshes use the preview until the shell publishes or rejects the write.
    pending_order: Option<Vec<String>>,
    items: Vec<DockItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DockReorderRequest {
    pub source_id: String,
    pub target_id: String,
    pub insert_after: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DockReorder {
    order: Vec<String>,
    items: Vec<DockItem>,
}

impl DockReorder {
    pub fn order(&self) -> &[String] {
        &self.order
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PinMetadata {
    pub id: String,
    pub name: String,
    pub icon_source: Option<String>,
    pub app_user_model_id: Option<String>,
    pub match_executables: Vec<String>,
}

impl DockModel {
    pub fn project_snapshot(
        &self,
        settings: &DockSettings,
        windows: &[WindowInfo],
        assignments: &WindowApplicationAssignments,
        applications: &[RegisteredApplication],
        pinned_applications: &[PinnedApplicationAssignment],
    ) -> Vec<DockItem> {
        lotus_core::dock::project_dock(
            windows,
            lotus_core::dock::DockProjection {
                pinned_apps: &settings.pinned_apps,
                hidden_executables: &settings.hidden_executables,
                item_order: self
                    .pending_order
                    .as_deref()
                    .unwrap_or(&settings.item_order),
                show_unpinned_running_apps: settings.show_unpinned_running_apps,
                assignments,
                applications,
                pinned_applications,
            },
        )
    }

    pub fn items(&self) -> &[DockItem] {
        &self.items
    }

    pub fn rebuild(&mut self, items: Vec<DockItem>) {
        self.items = items;
    }

    pub fn prepare_reorder(
        &self,
        order: &[String],
        request: &DockReorderRequest,
    ) -> Option<DockReorder> {
        let source_index = source_index_for_identity(&self.items, &request.source_id)?;
        let target_index = source_index_for_identity(&self.items, &request.target_id)?;
        let destination = lotus_core::reorder::destination_index(
            self.items.len(),
            source_index,
            target_index,
            request.insert_after,
        )?;
        if source_index == destination {
            return None;
        }

        let mut reordered = self.items.clone();
        let moved = reordered.remove(source_index);
        reordered.insert(destination, moved);
        let source_id = &self.items[source_index].id;
        let target_id = &self.items[target_index].id;
        let mut full_order = Vec::with_capacity(order.len() + self.items.len());
        for id in order.iter().chain(self.items.iter().map(|item| &item.id)) {
            if !full_order
                .iter()
                .any(|saved: &String| saved.eq_ignore_ascii_case(id))
            {
                full_order.push(id.clone());
            }
        }
        full_order.retain(|id| !id.eq_ignore_ascii_case(source_id));
        let target_position = full_order
            .iter()
            .position(|id| id.eq_ignore_ascii_case(target_id))?;
        full_order.insert(
            target_position + usize::from(request.insert_after),
            source_id.clone(),
        );
        Some(DockReorder {
            order: full_order,
            items: reordered,
        })
    }

    pub fn prepare_pinned(
        &self,
        applied: &DockSettings,
        source_index: usize,
        pinned: bool,
        metadata: Option<PinMetadata>,
    ) -> Option<PreparedSettings> {
        let item = self.items.get(source_index)?;
        if item.is_pinned == pinned {
            return None;
        }

        let mut settings = applied.clone();
        if pinned {
            if !item.pin_eligible {
                return None;
            }
            let metadata = metadata?;
            let launch = item.launch.as_ref()?;
            let signature = launch.signature();
            if settings.pinned_apps.iter().any(|pin| {
                LaunchSpec::new(&pin.launch_target, pin.arguments.as_deref())
                    .is_some_and(|saved| saved.signature() == signature)
            }) {
                return None;
            }
            let pin_id = next_pin_id(&settings.pinned_apps, &metadata.id);
            settings.pinned_apps.push(PinnedApp {
                id: pin_id.clone(),
                name: metadata.name,
                launch_target: launch.target.clone(),
                arguments: launch.arguments.clone(),
                icon_source: metadata.icon_source,
                app_user_model_id: metadata.app_user_model_id,
                match_executables: metadata.match_executables,
                ..Default::default()
            });
            insert_item_order(&mut settings.item_order, &self.items, source_index, &pin_id);
        } else {
            settings
                .pinned_apps
                .retain(|pin| !pin.id.eq_ignore_ascii_case(&item.id));
        }

        Some(PreparedSettings::new(settings))
    }

    pub fn preview_reorder(&mut self, reorder: DockReorder) {
        self.items = reorder.items;
        self.pending_order = Some(reorder.order);
    }

    pub fn finish_reorder(&mut self) {
        self.pending_order = None;
    }
}

fn insert_item_order(
    order: &mut Vec<String>,
    items: &[DockItem],
    source_index: usize,
    id: &str,
) {
    if order.iter().any(|saved| saved.eq_ignore_ascii_case(id)) {
        return;
    }
    let next = items
        .iter()
        .skip(source_index + 1)
        .find_map(|item| {
            order
                .iter()
                .position(|saved| saved.eq_ignore_ascii_case(&item.id))
        })
        .unwrap_or(order.len());
    order.insert(next, id.to_owned());
}

fn next_pin_id(pins: &[PinnedApp], preferred: &str) -> String {
    if !pins
        .iter()
        .any(|pin| pin.id.eq_ignore_ascii_case(preferred))
    {
        return preferred.to_owned();
    }

    let mut suffix = 2_u32;
    loop {
        let candidate = format!("{preferred}#{suffix}");
        if !pins
            .iter()
            .any(|pin| pin.id.eq_ignore_ascii_case(&candidate))
        {
            return candidate;
        }
        suffix = suffix.saturating_add(1);
    }
}
