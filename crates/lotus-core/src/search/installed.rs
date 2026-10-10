use std::collections::{BTreeMap, HashMap};

use super::{ApplicationEntry, InstalledLauncher};
use crate::application::{
    ApplicationKey, LaunchSpec, RegisteredApplication, is_shared_host_executable,
    normalized_executable_name,
};

#[derive(Clone, Debug)]
pub struct InstalledCatalog {
    pub applications: Vec<RegisteredApplication>,
    pub launchers: Vec<InstalledLauncher>,
    pub duplicate_merges: usize,
    pub ambiguous_aliases: usize,
}

/// Discovery supplies the actual invocation and its resolved effective launch.
/// The latter identifies duplicate shortcut aliases, including embedded arguments.
pub struct InstalledCatalogCandidate {
    pub application: RegisteredApplication,
    pub search_entry: ApplicationEntry,
    pub preference: u8,
    pub effective_launch: LaunchSpec,
}

impl InstalledCatalog {
    pub fn new(candidates: &[InstalledCatalogCandidate]) -> Self {
        let mut parents = (0..candidates.len()).collect::<Vec<_>>();
        let mut component_ids = candidates
            .iter()
            .map(|candidate| {
                candidate
                    .application
                    .app_user_model_id
                    .as_deref()
                    .map(str::to_lowercase)
            })
            .collect::<Vec<_>>();
        let mut owners = HashMap::<String, Vec<usize>>::new();
        for (index, candidate) in candidates.iter().enumerate() {
            for key in strong_merge_keys(&candidate.application) {
                if let Some(existing) = owners.get(&key) {
                    for &existing in existing {
                        union_if_compatible(
                            &mut parents,
                            &mut component_ids,
                            existing,
                            index,
                        );
                    }
                }
                owners.entry(key).or_default().push(index);
            }
        }
        let mut groups = BTreeMap::<usize, Vec<usize>>::new();
        for index in 0..candidates.len() {
            let root = find(&mut parents, index);
            groups.entry(root).or_default().push(index);
        }
        let duplicate_merges = candidates.len().saturating_sub(groups.len());
        let mut applications = Vec::with_capacity(groups.len());
        let mut launchers: Vec<InstalledLauncher> = Vec::with_capacity(candidates.len());
        for indices in groups.into_values() {
            let preferred = indices
                .iter()
                .copied()
                .min_by_key(|&index| (candidates[index].preference, index))
                .expect("catalogue group is not empty");
            let mut application = candidates[preferred].application.clone();
            for &index in &indices {
                if index == preferred {
                    continue;
                }
                merge_registered_application(
                    &mut application,
                    &candidates[index].application,
                );
            }
            let application_index = applications.len();
            let mut indices = indices;
            indices.sort_by_key(|&index| (candidates[index].preference, index));
            let mut launch_positions = HashMap::new();
            for index in indices {
                let candidate = &candidates[index];
                let signature = candidate.effective_launch.signature();
                if let Some(&position) = launch_positions.get(&signature) {
                    let retained: &mut InstalledLauncher = &mut launchers[position];
                    retained
                        .launch_aliases
                        .push(candidate.application.launch.clone());
                    retained.launch_aliases.sort();
                    retained.launch_aliases.dedup();
                    continue;
                }
                launch_positions.insert(signature, launchers.len());
                let mut entry = candidate.search_entry.clone();
                if entry.app_user_model_id.is_none() {
                    entry
                        .app_user_model_id
                        .clone_from(&application.app_user_model_id);
                }
                launchers.push(InstalledLauncher {
                    application_index,
                    entry,
                    launch_aliases: vec![
                        candidate.application.launch.clone(),
                        candidate.effective_launch.clone(),
                    ],
                });
            }
            applications.push(application);
        }
        let ambiguous_aliases = ambiguous_alias_count(&applications);
        Self {
            applications,
            launchers,
            duplicate_merges,
            ambiguous_aliases,
        }
    }
}

fn strong_merge_keys(application: &RegisteredApplication) -> Vec<String> {
    let mut keys = Vec::new();
    if let Some(id) = application.app_user_model_id.as_deref() {
        keys.push(format!("registered:{}", id.to_lowercase()));
    }
    let shared_host = application.is_host_app
        || application
            .canonical_executables
            .iter()
            .filter_map(|path| normalized_executable_name(path))
            .any(|name| is_shared_host_executable(&name));
    if !shared_host {
        keys.push(format!("launch:{}", application.launch.signature()));
        keys.extend(
            application
                .launch_aliases
                .iter()
                .map(|launch| format!("launch:{}", launch.signature())),
        );
    }
    keys.extend(
        application
            .provider_keys
            .iter()
            .map(|key| format!("provider:{key}")),
    );
    keys.sort();
    keys.dedup();
    keys
}

fn merge_registered_application(
    retained: &mut RegisteredApplication,
    duplicate: &RegisteredApplication,
) {
    if !matches!(retained.key, ApplicationKey::Registered(_))
        && matches!(duplicate.key, ApplicationKey::Registered(_))
    {
        retained.key.clone_from(&duplicate.key);
        retained.id.clone_from(&duplicate.id);
        retained
            .app_user_model_id
            .clone_from(&duplicate.app_user_model_id);
    }
    retained.launch_aliases.push(duplicate.launch.clone());
    retained
        .launch_aliases
        .extend(duplicate.launch_aliases.iter().cloned());
    retained
        .canonical_executables
        .extend(duplicate.canonical_executables.iter().cloned());
    retained
        .executable_aliases
        .extend(duplicate.executable_aliases.iter().cloned());
    retained
        .provider_keys
        .extend(duplicate.provider_keys.iter().cloned());
    retained.is_host_app |= duplicate.is_host_app;
    retained.launch_aliases.sort();
    retained.launch_aliases.dedup();
    retained.canonical_executables.sort();
    retained.canonical_executables.dedup();
    retained.executable_aliases.sort();
    retained.executable_aliases.dedup();
    retained.provider_keys.sort();
    retained.provider_keys.dedup();
}

fn ambiguous_alias_count(applications: &[RegisteredApplication]) -> usize {
    let mut aliases = HashMap::<&str, usize>::new();
    for application in applications {
        for alias in &application.executable_aliases {
            *aliases.entry(alias).or_default() += 1;
        }
    }
    aliases.values().filter(|&&count| count > 1).count()
}

fn find(parents: &mut [usize], index: usize) -> usize {
    if parents[index] != index {
        parents[index] = find(parents, parents[index]);
    }
    parents[index]
}

fn union_if_compatible(
    parents: &mut [usize],
    component_ids: &mut [Option<String>],
    left: usize,
    right: usize,
) {
    let left = find(parents, left);
    let right = find(parents, right);
    if left == right
        || matches!(
            (&component_ids[left], &component_ids[right]),
            (Some(left), Some(right)) if left != right
        )
    {
        return;
    }
    let root = left.min(right);
    let child = left.max(right);
    parents[left] = root;
    parents[right] = root;
    if component_ids[root].is_none() {
        component_ids[root] = component_ids[child].take();
    }
}
