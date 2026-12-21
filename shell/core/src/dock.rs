use std::collections::HashMap;
use std::path::Path;

use crate::application::{
    ApplicationIdentity, ApplicationKey, ApplicationPresentation,
    ApplicationPresentationIcon, ApplicationResolution, LaunchSpec,
    PinnedApplicationAssignment, RegisteredApplication, WindowApplicationAssignments,
    is_reliable_application_identity, is_shared_host_executable,
};
use crate::settings::PinnedApp;
use crate::window::{TrackedWindowKey, WindowInfo};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DockItem {
    pub application_key: ApplicationKey,
    pub id: String,
    pub display_name: String,
    /// A hosted window can be focused even when it has no independent launch command.
    pub launch: Option<LaunchSpec>,
    pub executable_path: String,
    pub icon_source: String,
    pub presentation_icon: ApplicationPresentationIcon,
    pub app_user_model_id: Option<String>,
    pub is_pinned: bool,
    pub pin_eligible: bool,
    pub pin_source: Option<TrackedWindowKey>,
    pub windows: Vec<WindowInfo>,
}

impl DockItem {
    #[must_use]
    pub fn application_identity(&self) -> ApplicationIdentity {
        ApplicationIdentity::new(
            self.app_user_model_id.as_deref(),
            Some(&self.id),
            Some(&self.executable_path),
            std::iter::empty(),
        )
    }

    pub fn is_running(&self) -> bool {
        !self.windows.is_empty()
    }

    pub fn initial(&self) -> String {
        self.display_name.chars().next().map_or_else(
            || "?".into(),
            |character| character.to_uppercase().collect(),
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DockProjection<'a> {
    pub pinned_apps: &'a [PinnedApp],
    pub hidden_executables: &'a [String],
    pub item_order: &'a [String],
    pub show_unpinned_running_apps: bool,
    pub assignments: &'a WindowApplicationAssignments,
    pub applications: &'a [RegisteredApplication],
    pub pinned_applications: &'a [PinnedApplicationAssignment],
}

pub fn project_dock(windows: &[WindowInfo], settings: DockProjection<'_>) -> Vec<DockItem> {
    let mut remaining = windows
        .iter()
        .filter(|window| !window.taskbar_suppressed)
        .filter(|window| {
            if settings.hidden_executables.is_empty() {
                return true;
            }
            let identity = window.application_identity();
            !settings
                .hidden_executables
                .iter()
                .any(|hidden| identity.has_executable_alias(hidden))
        })
        .map(|window| (window, settings.assignments.group_key(window.key())))
        .collect::<Vec<_>>();
    let mut items = Vec::new();

    for (pin_index, pinned) in settings.pinned_apps.iter().enumerate() {
        let assignment = settings.pinned_applications.get(pin_index);
        let launch = LaunchSpec::new(&pinned.launch_target, pinned.arguments.as_deref());
        let key = assignment.map_or_else(
            || ApplicationKey::from_pin_fallback(pinned, launch.as_ref()),
            |assignment| assignment.key.clone(),
        );
        let registered = assignment
            .and_then(|assignment| assignment.registered_index)
            .and_then(|index| settings.applications.get(index))
            .filter(|application| application.key == key);
        let launcher = assignment
            .and_then(|pin| pin.launcher.as_ref())
            .filter(|_| registered.is_some());
        let matches = claim_windows(&mut remaining, &key, pin_index, settings);
        let executable_path = matches.first().map_or_else(
            || {
                registered
                    .and_then(|application| application.canonical_executables.first())
                    .cloned()
                    .unwrap_or_else(|| pinned.launch_target.clone())
            },
            |window| path_text(&window.executable_path),
        );
        let icon_source = registered.map_or_else(
            || {
                pinned
                    .icon_source
                    .clone()
                    .unwrap_or_else(|| executable_path.clone())
            },
            |application| {
                launcher
                    .map_or(&application.icon_source, |entry| &entry.icon_source)
                    .clone()
            },
        );

        items.push(DockItem {
            application_key: key,
            id: pinned.id.clone(),
            display_name: registered.map_or_else(
                || pinned.name.clone(),
                |application| {
                    launcher
                        .map_or(&application.name, |entry| &entry.name)
                        .clone()
                },
            ),
            launch,
            icon_source: icon_source.clone(),
            presentation_icon: ApplicationPresentationIcon::Source(icon_source),
            app_user_model_id: pinned
                .app_user_model_id
                .as_deref()
                .filter(|identity| is_reliable_application_identity(identity))
                .map(str::to_owned)
                .or_else(|| {
                    registered.and_then(|application| application.app_user_model_id.clone())
                })
                .or_else(|| {
                    matches.iter().find_map(|window| {
                        window.application_facts.reliable_id().map(str::to_owned)
                    })
                }),
            executable_path,
            is_pinned: true,
            pin_eligible: true,
            pin_source: None,
            windows: matches,
        });
    }

    if settings.show_unpinned_running_apps {
        append_unpinned(
            &mut items,
            &remaining,
            settings.assignments,
            settings.applications,
        );
    }

    apply_saved_order(&mut items, settings.item_order);
    items
}

/// Pins claim windows in saved pin order, except that an exact launcher
/// match reserves a window for that variant. Preserve tracker order in both lists.
fn claim_windows(
    remaining: &mut Vec<(&WindowInfo, ApplicationKey)>,
    key: &ApplicationKey,
    pin_index: usize,
    settings: DockProjection<'_>,
) -> Vec<WindowInfo> {
    let mut matches = Vec::new();
    remaining.retain(|(window, group)| {
        if group != key {
            return true;
        }
        let preferred_pin = settings
            .assignments
            .launcher_by_window
            .get(&window.key())
            .and_then(|entry| {
                settings
                    .pinned_applications
                    .iter()
                    .position(|pin| &pin.key == key && pin.launcher.as_ref() == Some(entry))
            });
        if preferred_pin.is_some_and(|preferred| preferred != pin_index) {
            return true;
        }
        matches.push((*window).clone());
        false
    });
    matches
}

fn append_unpinned(
    items: &mut Vec<DockItem>,
    remaining: &[(&WindowInfo, ApplicationKey)],
    assignments: &WindowApplicationAssignments,
    applications: &[RegisteredApplication],
) {
    struct Group {
        key: ApplicationKey,
        registered_index: Option<usize>,
        presentation: ApplicationPresentation,
        windows: Vec<WindowInfo>,
    }
    let mut group_indices = HashMap::<&ApplicationKey, usize>::new();
    let mut groups = Vec::new();

    for (window, key) in remaining {
        let registered_index = match assignments.by_window.get(&window.key()) {
            Some(ApplicationResolution::Resolved {
                registered_index, ..
            }) => Some(*registered_index),
            _ => None,
        };
        let index = *group_indices.entry(key).or_insert_with(|| {
            let presentation = assignments.presentation(window).into_owned();
            groups.push(Group {
                key: key.clone(),
                registered_index,
                presentation,
                windows: Vec::new(),
            });
            groups.len() - 1
        });
        groups[index].windows.push((*window).clone());
    }

    groups.sort_by_cached_key(|group| group.presentation.display_name.to_lowercase());

    items.extend(groups.into_iter().map(|group| {
        let Group {
            key,
            registered_index,
            presentation,
            windows,
        } = group;
        let registered = registered_index
            .and_then(|index| applications.get(index))
            .filter(|app| app.key == key);
        // A mixed group keeps its registered default, independent of Z order.
        let variant = registered.and_then(|_| {
            let first = assignments
                .launcher_by_window
                .get(&windows.first()?.key())?;
            windows
                .iter()
                .all(|window| {
                    assignments.launcher_by_window.get(&window.key()) == Some(first)
                })
                .then_some(first)
        });
        let mut presentation = presentation;
        let (launch, pin_source, pin_eligible) = if let Some(app) = registered {
            let allowed = windows
                .iter()
                .any(|window| assignments.can_pin(window.key()));
            let mut launch = app.launch.clone();
            if let Some(entry) = variant
                && let Some(command) =
                    LaunchSpec::new(&entry.launch_target, entry.invocation_arguments())
            {
                launch = command;
                presentation.display_name.clone_from(&entry.name);
                presentation.icon =
                    ApplicationPresentationIcon::Source(entry.icon_source.clone());
            }
            (Some(launch), None, allowed)
        } else {
            let (command, source) = running_launch(&windows, assignments);
            (command, source, source.is_some())
        };
        let executable_path = windows
            .first()
            .map_or_else(String::new, |window| path_text(&window.executable_path));
        let icon_source = presentation.icon.fallback_path().to_owned();
        DockItem {
            application_key: key.clone(),
            id: registered.map_or_else(
                || application_key_text(&key),
                |application| application.id.clone(),
            ),
            display_name: presentation.display_name,
            launch,
            icon_source,
            presentation_icon: presentation.icon,
            app_user_model_id: registered
                .and_then(|application| application.app_user_model_id.clone())
                .or_else(|| {
                    windows.iter().find_map(|window| {
                        window.application_facts.reliable_id().map(str::to_owned)
                    })
                }),
            executable_path,
            is_pinned: false,
            pin_eligible,
            pin_source,
            windows,
        }
    }));
}

/// Keep a command and its source together. A window can forbid pinning and
/// still provide a valid Open command.
fn running_launch(
    windows: &[WindowInfo],
    assignments: &WindowApplicationAssignments,
) -> (Option<LaunchSpec>, Option<TrackedWindowKey>) {
    let mut open_only = None;
    for window in windows {
        let source = window.key();
        let Some(ApplicationResolution::Unregistered { key, launch }) =
            assignments.by_window.get(&source)
        else {
            continue;
        };
        if matches!(key, ApplicationKey::Ephemeral(_)) {
            continue;
        }
        let command = launch
            .clone()
            .or_else(|| LaunchSpec::new(window.executable_path.to_str()?, None))
            .filter(|command| {
                command.arguments.is_some() || !is_shared_host_executable(&command.target)
            });
        if let Some(command) = command {
            if assignments.can_pin(source) {
                return (Some(command), Some(source));
            }
            open_only.get_or_insert(command);
        }
    }
    (open_only, None)
}

fn application_key_text(key: &ApplicationKey) -> String {
    match key {
        ApplicationKey::Registered(value)
        | ApplicationKey::LaunchSignature(value)
        | ApplicationKey::ExecutablePath(value) => value.clone(),
        ApplicationKey::Ephemeral(key) => {
            format!("window:{}:{}", key.id.get(), key.incarnation)
        }
    }
}

fn apply_saved_order(items: &mut [DockItem], saved_order: &[String]) {
    let mut order = HashMap::new();
    for (index, id) in saved_order.iter().enumerate() {
        order.entry(case_key(id)).or_insert(index);
    }

    items.sort_by_key(|item| {
        order
            .get(&case_key(&item.id))
            .copied()
            .unwrap_or(usize::MAX)
    });
}

fn case_key(value: &str) -> String {
    value.to_lowercase()
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
