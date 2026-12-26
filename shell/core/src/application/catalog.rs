//! Match native observations to an immutable catalog. Only registered indices
//! from this snapshot can be used to select a launch or presentation.
use std::collections::HashMap;

use super::{
    ApplicationCandidates, ApplicationEntry, ApplicationKey, ApplicationResolution,
    InstalledLauncher, LaunchSpec, PinnedApplicationAssignment, RegisteredApplication,
    ResolutionEvidence, is_reliable_registered_id, is_shared_host_executable,
    normalized_executable_name, normalized_path, normalized_value,
};
use crate::settings::PinnedApp;
use crate::window::WindowInfo;

#[derive(Clone, Debug, Default)]
struct ApplicationCatalogIndex {
    application_keys: HashMap<ApplicationKey, CandidateSet>,
    application_ids: HashMap<String, CandidateSet>,
    registered_ids: HashMap<String, CandidateSet>,
    launcher_aliases: HashMap<(usize, String), CandidateSet>,
    pin_launch_signatures: HashMap<String, CandidateSet>,
    launch_signatures: HashMap<String, CandidateSet>,
    provider_keys: HashMap<String, CandidateSet>,
    executable_paths: HashMap<String, CandidateSet>,
    executable_aliases: HashMap<String, CandidateSet>,
}

type CandidateSet = ApplicationCandidates<usize>;

#[derive(Clone, Debug)]
pub struct ApplicationCatalogSnapshot {
    pub generation: u64,
    pub applications: Box<[RegisteredApplication]>,
    pub launchers: Box<[InstalledLauncher]>,
    index: ApplicationCatalogIndex,
}

impl ApplicationKey {
    pub(crate) fn from_pin_fallback(pin: &PinnedApp, launch: Option<&LaunchSpec>) -> Self {
        if let Some(id) = registered_pin_id(pin) {
            return Self::Registered(id);
        }
        launch.map_or_else(
            || Self::LaunchSignature(pin.id.clone()),
            Self::from_launch_fallback,
        )
    }
}

fn registered_pin_id(pin: &PinnedApp) -> Option<String> {
    pin.app_user_model_id
        .as_deref()
        .filter(|id| is_reliable_registered_id(id))
        .and_then(normalized_value)
}

impl ApplicationCatalogSnapshot {
    #[must_use]
    pub fn new(generation: u64, applications: Vec<RegisteredApplication>) -> Self {
        Self::with_launchers(generation, applications, Vec::new())
    }

    #[must_use]
    pub fn with_launchers(
        generation: u64,
        applications: Vec<RegisteredApplication>,
        launchers: Vec<InstalledLauncher>,
    ) -> Self {
        let mut index = ApplicationCatalogIndex::default();
        for (position, application) in applications.iter().enumerate() {
            insert(
                &mut index.application_keys,
                Some(application.key.clone()),
                position,
            );
            insert(
                &mut index.application_ids,
                Some(application.id.clone()),
                position,
            );
            if let Some(id) = application.app_user_model_id.as_deref() {
                insert(&mut index.registered_ids, normalized_value(id), position);
            }
            for launch in
                std::iter::once(&application.launch).chain(&application.launch_aliases)
            {
                insert(
                    &mut index.pin_launch_signatures,
                    Some(launch.signature()),
                    position,
                );
                if launch.arguments.is_some() || !application.is_shared_host() {
                    insert(
                        &mut index.launch_signatures,
                        Some(launch.signature()),
                        position,
                    );
                }
            }
            for key in &application.provider_keys {
                insert(&mut index.provider_keys, Some(key.clone()), position);
            }
            for path in &application.canonical_executables {
                insert(&mut index.executable_paths, normalized_path(path), position);
            }
            for alias in &application.executable_aliases {
                insert(
                    &mut index.executable_aliases,
                    normalized_executable_name(alias),
                    position,
                );
            }
        }
        for (position, launcher) in launchers.iter().enumerate() {
            for alias in &launcher.launch_aliases {
                insert(
                    &mut index.launcher_aliases,
                    Some((launcher.application_index, alias.signature())),
                    position,
                );
            }
        }
        Self {
            generation,
            applications: applications.into_boxed_slice(),
            launchers: launchers.into_boxed_slice(),
            index,
        }
    }

    #[must_use]
    pub fn application(&self, index: usize) -> Option<&RegisteredApplication> {
        self.applications.get(index)
    }

    #[must_use]
    pub fn application_for_key(
        &self,
        key: &ApplicationKey,
    ) -> Option<&RegisteredApplication> {
        self.application(self.application_index_for_key(key)?)
    }

    /// A shortcut may have several aliases. Shared aliases cannot choose a
    /// profile, even if we already know which registered app owns the window.
    #[must_use]
    pub fn launcher_for(
        &self,
        index: usize,
        launch: &LaunchSpec,
    ) -> Option<&ApplicationEntry> {
        let position = self
            .index
            .launcher_aliases
            .get(&(index, launch.signature()))?
            .unique()?;
        Some(&self.launchers.get(*position)?.entry)
    }

    fn application_index_for_key(&self, key: &ApplicationKey) -> Option<usize> {
        self.index.application_keys.get(key)?.unique().copied()
    }

    #[must_use]
    pub fn key_for_external_identifier(&self, value: &str) -> Option<ApplicationKey> {
        let id = value.trim();
        match lookup(
            &self.index.application_ids,
            (!id.is_empty()).then(|| id.to_owned()),
        ) {
            Lookup::Missing => {}
            result => return self.key_from_lookup(result),
        }
        if is_reliable_registered_id(id) {
            return match lookup(&self.index.registered_ids, normalized_value(id)) {
                Lookup::Missing => normalized_value(id).map(ApplicationKey::Registered),
                result => self.key_from_lookup(result),
            };
        }
        let (index, _) = self.executable_match(id).unique()?;
        Some(self.applications[index].key.clone())
    }

    #[must_use]
    fn key_for_pin(&self, pin: &PinnedApp, launch: &LaunchSpec) -> ApplicationKey {
        if let Some(id) = registered_pin_id(pin) {
            return self
                .key_from_lookup(lookup(&self.index.registered_ids, Some(id.clone())))
                .unwrap_or(ApplicationKey::Registered(id));
        }
        if let Some(key) = self.key_from_lookup(lookup(
            &self.index.registered_ids,
            normalized_value(&pin.id),
        )) {
            return key;
        }
        let signature = lookup(&self.index.pin_launch_signatures, Some(launch.signature()));
        if let Some(key) = self.key_from_lookup(signature) {
            return key;
        }
        let fallback = ApplicationKey::from_launch_fallback(launch);
        // An alias must never redirect a specific invocation to a different profile.
        if launch.arguments.is_none() && matches!(signature, Lookup::Missing) {
            for alias in &pin.match_executables {
                let Some(name) = normalized_executable_name(alias) else {
                    continue;
                };
                // Preserve the installation path when checking the executable's own alias.
                let executable = match &fallback {
                    ApplicationKey::ExecutablePath(path)
                        if normalized_executable_name(path).as_ref() == Some(&name) =>
                    {
                        path
                    }
                    _ => &name,
                };
                if let Some((index, _)) = self.executable_match(executable).unique() {
                    return self.applications[index].key.clone();
                }
            }
        }
        fallback
    }

    fn key_from_lookup(&self, result: Lookup) -> Option<ApplicationKey> {
        let Lookup::Unique(index) = result else {
            return None;
        };
        self.application(index).map(|app| app.key.clone())
    }

    #[must_use]
    pub fn safe_executable_aliases(
        &self,
        application: &RegisteredApplication,
    ) -> Vec<String> {
        application
            .executable_aliases
            .iter()
            .filter(|alias| {
                self.alias_index(alias)
                    .is_some_and(|index| self.applications[index].key == application.key)
            })
            .cloned()
            .collect()
    }

    fn alias_index(&self, alias: &str) -> Option<usize> {
        let alias = normalized_executable_name(alias)?;
        self.executable_match(&alias)
            .unique()
            .map(|(index, _)| index)
    }

    // An exact path can distinguish two installations with the same filename.
    // A host or ambiguous path cannot be rescued by a weaker filename match.
    fn executable_match(&self, executable: &str) -> ExecutableMatch {
        if is_shared_host_executable(executable) {
            return ExecutableMatch::Shared;
        }
        let path = normalized_path(executable).filter(|path| path.contains('\\'));
        let has_path = path.is_some();
        let path = lookup(&self.index.executable_paths, path);
        let (result, evidence) = match path {
            Lookup::Missing => (
                lookup(
                    &self.index.executable_aliases,
                    normalized_executable_name(executable),
                ),
                ResolutionEvidence::UniqueExecutableAlias,
            ),
            _ => (path, ResolutionEvidence::ExactExecutablePath),
        };
        match result {
            Lookup::Unique(index) if !self.applications[index].is_shared_host() => {
                // A portable copy can share a filename with the installed app.
                // Keep aliases for launchers whose actual binary is a different name.
                if has_path && evidence == ResolutionEvidence::UniqueExecutableAlias {
                    let name = normalized_executable_name(executable);
                    if self.applications[index]
                        .canonical_executables
                        .iter()
                        .any(|known| {
                            known.contains(['/', '\\'])
                                && normalized_executable_name(known) == name
                        })
                    {
                        return ExecutableMatch::Missing;
                    }
                }
                ExecutableMatch::Unique(index, evidence)
            }
            Lookup::Missing => ExecutableMatch::Missing,
            _ => ExecutableMatch::Shared,
        }
    }
}

enum ExecutableMatch {
    Unique(usize, ResolutionEvidence),
    Shared,
    Missing,
}

impl ExecutableMatch {
    const fn unique(&self) -> Option<(usize, ResolutionEvidence)> {
        match *self {
            Self::Unique(index, evidence) => Some((index, evidence)),
            Self::Shared | Self::Missing => None,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ApplicationAssociations {
    pub pins: Vec<PinnedApplicationAssignment>,
    executable_aliases: HashMap<String, AssociationCandidate>,
}

type AssociationCandidate = ApplicationCandidates<ApplicationKey>;

impl ApplicationAssociations {
    #[must_use]
    pub fn from_pins(pins: &[PinnedApp], catalog: &ApplicationCatalogSnapshot) -> Self {
        let mut executable_aliases = HashMap::new();
        let mut assignments = Vec::with_capacity(pins.len());
        for pin in pins {
            let launch = LaunchSpec::new(&pin.launch_target, pin.arguments.as_deref());
            let key = launch.as_ref().map_or_else(
                || ApplicationKey::from_pin_fallback(pin, None),
                |launch| catalog.key_for_pin(pin, launch),
            );
            let registered_index = catalog.application_index_for_key(&key);
            let launcher = registered_index
                .zip(launch.as_ref())
                .and_then(|(index, spec)| catalog.launcher_for(index, spec))
                .cloned();
            assignments.push(PinnedApplicationAssignment {
                launcher,
                registered_index,
                key: key.clone(),
            });
            if launch.is_none_or(|launch| {
                launch.arguments.is_some() && registered_index.is_none()
            }) {
                continue;
            }
            for alias in &pin.match_executables {
                let Some(alias) = normalized_executable_name(alias) else {
                    continue;
                };
                if catalog.alias_index(&alias).is_none() {
                    continue;
                }
                insert(&mut executable_aliases, Some(alias), key.clone());
            }
        }
        Self {
            pins: assignments,
            executable_aliases,
        }
    }
}

impl ApplicationCatalogSnapshot {
    /// The adapter decodes native command lines only when stronger evidence misses.
    #[must_use]
    pub fn resolve_window(
        &self,
        window: &WindowInfo,
        associations: &ApplicationAssociations,
        provider_keys: impl FnOnce() -> Vec<String>,
    ) -> ApplicationResolution {
        let facts = &window.application_facts;
        if let Some(id) = facts.reliable_id().and_then(normalized_value) {
            return resolve_lookup(
                &self.index.registered_ids,
                Some(id.clone()),
                self,
                ResolutionEvidence::ExactRegisteredId,
            )
            .unwrap_or_else(|| ApplicationResolution::Unregistered {
                key: ApplicationKey::Registered(id),
                launch: facts.relaunch.clone(),
            });
        }
        if let Some(relaunch) = facts.relaunch.as_ref()
            && let Some(resolution) = resolve_lookup(
                &self.index.launch_signatures,
                Some(relaunch.signature()),
                self,
                ResolutionEvidence::ExactRelaunch,
            )
        {
            return resolution;
        }
        for provider_key in provider_keys() {
            if let Some(resolution) = resolve_lookup(
                &self.index.provider_keys,
                Some(provider_key),
                self,
                ResolutionEvidence::ExactProviderKey,
            ) {
                return resolution;
            }
        }
        let executable_path = window.executable_path.to_string_lossy();
        // Unmatched explicit arguments are still identity evidence. Never
        // collapse them onto another invocation just because the binary matches.
        if let Some(relaunch) = facts
            .relaunch
            .as_ref()
            .filter(|launch| launch.arguments.is_some())
        {
            return ApplicationResolution::Unregistered {
                key: ApplicationKey::from_launch_fallback(relaunch),
                launch: Some(relaunch.clone()),
            };
        }
        let executable = self.executable_match(&executable_path);
        if let ExecutableMatch::Unique(index, evidence) = executable {
            if evidence == ResolutionEvidence::UniqueExecutableAlias
                && let Some(alias) = normalized_executable_name(&executable_path)
                && let Some(association) = associations.executable_aliases.get(&alias)
            {
                return match association.unique() {
                    Some(key) => ApplicationResolution::Associated { key: key.clone() },
                    None => ApplicationResolution::Ambiguous {
                        evidence: ResolutionEvidence::ExplicitAssociation,
                        candidate_count: association.count(),
                    },
                };
            }
            return ApplicationResolution::Resolved {
                key: self.applications[index].key.clone(),
                registered_index: index,
                evidence,
            };
        }
        let key = if matches!(executable, ExecutableMatch::Shared) {
            ApplicationKey::Ephemeral(window.key())
        } else if let Some(relaunch) = &facts.relaunch {
            ApplicationKey::from_launch_fallback(relaunch)
        } else {
            normalized_path(&executable_path).map_or_else(
                || ApplicationKey::Ephemeral(window.key()),
                ApplicationKey::ExecutablePath,
            )
        };
        ApplicationResolution::Unregistered {
            key,
            launch: facts.relaunch.clone(),
        }
    }
}

#[derive(Clone, Copy)]
enum Lookup {
    Unique(usize),
    Ambiguous(usize),
    Missing,
}

fn lookup(index: &HashMap<String, CandidateSet>, key: Option<String>) -> Lookup {
    key.and_then(|key| index.get(&key))
        .map_or(Lookup::Missing, |set| match set.unique() {
            Some(index) => Lookup::Unique(*index),
            None => Lookup::Ambiguous(set.count()),
        })
}

fn resolve_lookup(
    index: &HashMap<String, CandidateSet>,
    key: Option<String>,
    catalog: &ApplicationCatalogSnapshot,
    evidence: ResolutionEvidence,
) -> Option<ApplicationResolution> {
    match lookup(index, key) {
        Lookup::Unique(index) => {
            catalog
                .application(index)
                .map(|application| ApplicationResolution::Resolved {
                    key: application.key.clone(),
                    registered_index: index,
                    evidence,
                })
        }
        Lookup::Ambiguous(candidate_count) => Some(ApplicationResolution::Ambiguous {
            evidence,
            candidate_count,
        }),
        Lookup::Missing => None,
    }
}

fn insert<K: std::hash::Hash + Eq, V: Clone + Ord>(
    index: &mut HashMap<K, ApplicationCandidates<V>>,
    key: Option<K>,
    value: V,
) {
    let Some(key) = key else {
        return;
    };
    match index.entry(key) {
        std::collections::hash_map::Entry::Vacant(entry) => {
            entry.insert(ApplicationCandidates::new(value));
        }
        std::collections::hash_map::Entry::Occupied(mut entry) => {
            entry.get_mut().insert(value);
        }
    }
}
