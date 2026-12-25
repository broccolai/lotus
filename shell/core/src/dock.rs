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

    /// A saved pin launches by target and arguments alone. Different window
    /// identities cannot make the same command launch two different apps.
    pub fn can_pin(&self, pins: &[PinnedApp]) -> bool {
        let Some(launch) = self
            .launch
            .as_ref()
            .filter(|_| self.pin_eligible && !self.is_pinned)
        else {
            return false;
        };
        let signature = launch.signature();
        !pins.iter().any(|pin| {
            LaunchSpec::new(&pin.launch_target, pin.arguments.as_deref())
                .is_some_and(|saved| saved.signature() == signature)
        })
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

fn visible_on_dock(window: &WindowInfo, hidden: &[String]) -> bool {
    if window.taskbar_suppressed {
        return false;
    }
    if hidden.is_empty() {
        return true;
    }
    let identity = window.application_identity();
    !hidden
        .iter()
        .any(|name| identity.has_executable_alias(name))
}

/// Update the window copies used by the picker without changing group order or artwork.
pub fn refresh_titles(items: &mut [DockItem], windows: &[WindowInfo]) {
    let titles = windows
        .iter()
        .map(|window| (window.key(), &window.title))
        .collect::<HashMap<_, _>>();
    for window in items.iter_mut().flat_map(|item| &mut item.windows) {
        if let Some(&title) = titles.get(&window.key())
            && window.title != *title
        {
            window.title.clone_from(title);
        }
    }
}

pub fn project_dock(windows: &[WindowInfo], settings: DockProjection<'_>) -> Vec<DockItem> {
    let mut pins = Vec::with_capacity(settings.pinned_apps.len());
    let mut groups = HashMap::<ApplicationKey, Vec<usize>>::new();
    for (index, pinned) in settings.pinned_apps.iter().enumerate() {
        let assignment = settings.pinned_applications.get(index);
        let launch = LaunchSpec::new(&pinned.launch_target, pinned.arguments.as_deref());
        let key = assignment.map_or_else(
            || ApplicationKey::from_pin_fallback(pinned, launch.as_ref()),
            |assignment| assignment.key.clone(),
        );
        groups.entry(key.clone()).or_default().push(index);
        pins.push(ProjectedPin {
            key,
            launch,
            assignment,
            windows: Vec::new(),
        });
    }

    let mut remaining = Vec::new();
    for window in windows
        .iter()
        .filter(|window| visible_on_dock(window, settings.hidden_executables))
    {
        let key = settings.assignments.group_key(window.key());
        if let Some(indices) = groups.get(&key) {
            let owner = pin_owner(indices, &pins, window, settings.assignments);
            pins[owner].windows.push(window.clone());
        } else if settings.show_unpinned_running_apps {
            remaining.push((window, key));
        }
    }

    let mut items = Vec::with_capacity(pins.len());
    for (pinned, pin) in settings.pinned_apps.iter().zip(pins) {
        let ProjectedPin {
            key,
            launch,
            assignment,
            windows: matches,
        } = pin;
        let registered = assignment
            .and_then(|assignment| assignment.registered_index)
            .and_then(|index| settings.applications.get(index))
            .filter(|application| application.key == key);
        let launcher = assignment
            .and_then(|pin| pin.launcher.as_ref())
            .filter(|_| registered.is_some());
        let executable_path = matches.first().map_or_else(
            || {
                registered
                    .and_then(|application| application.canonical_executables.first())
                    .cloned()
                    .unwrap_or_else(|| pinned.launch_target.clone())
            },
            |window| path_text(&window.executable_path),
        );
        // An app-wide catalog row cannot distinguish profiles while their
        // individual shortcuts are missing during a refresh.
        let shared = groups[&key].len() > 1;
        let (display_name, icon_source) = if let Some(entry) = launcher {
            (&entry.name, &entry.icon_source)
        } else if let Some(app) = registered.filter(|_| !shared) {
            (&app.name, &app.icon_source)
        } else {
            let icon = pinned
                .icon_source
                .as_ref()
                .or_else(|| registered.map(|app| &app.icon_source))
                .unwrap_or(&executable_path);
            (&pinned.name, icon)
        };

        items.push(DockItem {
            application_key: key,
            id: pinned.id.clone(),
            display_name: display_name.clone(),
            launch,
            icon_source: icon_source.clone(),
            presentation_icon: ApplicationPresentationIcon::Source(icon_source.clone()),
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

struct ProjectedPin<'a> {
    key: ApplicationKey,
    launch: Option<LaunchSpec>,
    assignment: Option<&'a PinnedApplicationAssignment>,
    windows: Vec<WindowInfo>,
}

/// Only compare invocations within one resolved application. A saved command
/// can still match while the installed shortcut is missing or changing.
/// Equivalent launcher aliases come next, then saved pin order breaks ties.
fn pin_owner(
    indices: &[usize],
    pins: &[ProjectedPin<'_>],
    window: &WindowInfo,
    assignments: &WindowApplicationAssignments,
) -> usize {
    let first = indices[0];
    if indices.len() == 1 {
        return first;
    }
    if let Some(command) = &window.application_facts.relaunch {
        let signature = command.signature();
        if let Some(&index) = indices.iter().find(|&&index| {
            pins[index]
                .launch
                .as_ref()
                .is_some_and(|launch| launch.signature() == signature)
        }) {
            return index;
        }
    }
    if let Some(entry) = assignments.launcher_by_window.get(&window.key())
        && let Some(&index) = indices.iter().find(|&&index| {
            pins[index].assignment.and_then(|pin| pin.launcher.as_ref()) == Some(entry)
        })
    {
        return index;
    }
    first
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
