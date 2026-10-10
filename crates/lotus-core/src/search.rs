mod catalog;
mod installed;
mod usage;
mod usage_store;
mod usage_writer;
use std::cmp::Reverse;
use std::collections::HashSet;

pub use catalog::compose_catalog;
pub use installed::{InstalledCatalog, InstalledCatalogCandidate};
pub use usage::SearchUsage;
pub use usage_store::SearchUsageStore;
pub use usage_writer::SearchUsageWriter;

use crate::application::{ApplicationIdentity, LaunchSpec, normalized_launch_target};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationEntry {
    pub name: String,
    pub launch_target: String,
    pub arguments: Option<String>,
    arguments_embedded_in_target: bool,
    pub icon_source: String,
    pub app_user_model_id: Option<String>,
    pub source: ApplicationSource,
    pub hidden_until_search: bool,
}

/// A launcher owned by one application in the same immutable installed catalog.
/// Several launchers can share an application without duplicating runtime groups.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstalledLauncher {
    pub application_index: usize,
    pub entry: ApplicationEntry,
    /// Equivalent invocations for this launcher, including its resolved target
    /// and shortcut aliases. Other profiles of the same application stay separate.
    pub launch_aliases: Vec<LaunchSpec>,
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum ApplicationSource {
    Running,
    #[default]
    Installed,
    Pinned,
}

impl ApplicationEntry {
    pub fn new(
        name: impl Into<String>,
        launch_target: impl Into<String>,
        icon_source: Option<String>,
    ) -> Self {
        let launch_target = launch_target.into();
        Self {
            name: name.into(),
            icon_source: icon_source
                .filter(|source| !source.trim().is_empty())
                .unwrap_or_else(|| launch_target.clone()),
            launch_target,
            arguments: None,
            arguments_embedded_in_target: false,
            app_user_model_id: None,
            source: ApplicationSource::default(),
            hidden_until_search: false,
        }
    }

    #[must_use]
    pub fn with_arguments(mut self, arguments: Option<&str>) -> Self {
        self.arguments = usage::normalized_arguments(arguments);
        self
    }

    #[must_use]
    pub fn with_embedded_arguments(mut self, arguments: Option<&str>) -> Self {
        self = self.with_arguments(arguments);
        self.arguments_embedded_in_target = self.arguments.is_some();
        self
    }

    #[must_use]
    pub fn invocation_arguments(&self) -> Option<&str> {
        (!self.arguments_embedded_in_target)
            .then_some(self.arguments.as_deref())
            .flatten()
    }

    #[must_use]
    pub fn with_app_user_model_id(mut self, app_user_model_id: impl Into<String>) -> Self {
        let app_user_model_id = app_user_model_id.into();
        self.app_user_model_id =
            (!app_user_model_id.trim().is_empty()).then_some(app_user_model_id);
        self
    }

    #[must_use]
    pub const fn with_source(mut self, source: ApplicationSource) -> Self {
        self.source = source;
        self
    }

    #[must_use]
    pub const fn hidden_until_search(mut self) -> Self {
        self.hidden_until_search = true;
        self
    }

    #[must_use]
    pub fn application_identity(&self) -> ApplicationIdentity {
        ApplicationIdentity::new(
            self.app_user_model_id.as_deref(),
            Some(&self.launch_target),
            None,
            std::iter::empty(),
        )
    }
}

#[derive(Clone, Debug, Default)]
pub struct SearchCatalog {
    entries: Vec<CatalogEntry>,
}

impl SearchCatalog {
    pub fn new(entries: impl IntoIterator<Item = ApplicationEntry>) -> Self {
        let mut seen_identities = HashSet::new();
        let mut catalog = Vec::new();

        for mut entry in entries {
            entry.name = entry.name.trim().into();
            entry.launch_target = entry.launch_target.trim().into();
            if entry.name.is_empty() || entry.launch_target.is_empty() {
                continue;
            }

            let normalized_name = normalize(&entry.name);
            if normalized_name.is_empty()
                || !seen_identities.insert(application_identity(&entry))
            {
                continue;
            }

            let ordinal = catalog.len();
            catalog.push(CatalogEntry {
                normalized_name_chars: normalized_name.chars().collect(),
                sort_name: entry.name.to_lowercase(),
                entry,
                ordinal,
            });
        }

        Self { entries: catalog }
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<&ApplicationEntry> {
        self.search_with_usage(query, limit, &SearchUsage::default())
    }

    pub fn entries_for_management(&self) -> impl Iterator<Item = &ApplicationEntry> {
        self.entries.iter().map(|candidate| &candidate.entry)
    }

    pub fn search_with_usage(
        &self,
        query: &str,
        limit: usize,
        usage: &SearchUsage,
    ) -> Vec<&ApplicationEntry> {
        let normalized_query = normalize(query);
        let query_tokens = query_tokens(&normalized_query);
        let mut ranked = self
            .entries
            .iter()
            .filter_map(|candidate| {
                if normalized_query.is_empty() && candidate.entry.hidden_until_search {
                    return None;
                }
                score(&candidate.normalized_name_chars, &query_tokens).map(|score| {
                    let usage = usage.rank(&candidate.entry);
                    (candidate, score, usage)
                })
            })
            .collect::<Vec<_>>();

        ranked.sort_by(
            |(left, left_score, left_usage), (right, right_score, right_usage)| {
                Reverse(left_score.quality)
                    .cmp(&Reverse(right_score.quality))
                    .then_with(|| Reverse(left_usage).cmp(&Reverse(right_usage)))
                    .then_with(|| {
                        if normalized_query.is_empty() {
                            std::cmp::Ordering::Equal
                        } else {
                            Reverse(left.entry.source).cmp(&Reverse(right.entry.source))
                        }
                    })
                    .then_with(|| left_score.penalty.cmp(&right_score.penalty))
                    .then_with(|| {
                        if normalized_query.is_empty() {
                            left.ordinal.cmp(&right.ordinal)
                        } else {
                            left.sort_name.cmp(&right.sort_name)
                        }
                    })
                    .then_with(|| left.entry.name.cmp(&right.entry.name))
                    .then_with(|| left.entry.launch_target.cmp(&right.entry.launch_target))
            },
        );

        ranked
            .into_iter()
            .take(limit)
            .map(|(candidate, _, _)| &candidate.entry)
            .collect()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Clone, Debug)]
struct CatalogEntry {
    entry: ApplicationEntry,
    normalized_name_chars: Vec<char>,
    sort_name: String,
    ordinal: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct MatchScore {
    quality: i32,
    penalty: i32,
}

fn score(candidate: &[char], query_tokens: &[Vec<char>]) -> Option<MatchScore> {
    if query_tokens.is_empty() {
        return Some(MatchScore {
            quality: 0,
            penalty: 0,
        });
    }

    let mut quality = 0;
    let mut penalty = 0;
    for token in query_tokens {
        let token = score_token(candidate, token)?;
        quality += token.quality;
        penalty += token.penalty;
    }

    penalty += i32::try_from(candidate.len()).unwrap_or(i32::MAX);
    Some(MatchScore { quality, penalty })
}

fn query_tokens(query: &str) -> Vec<Vec<char>> {
    query
        .split_whitespace()
        .map(|token| token.chars().collect())
        .collect()
}

fn score_token(candidate: &[char], token: &[char]) -> Option<MatchScore> {
    if candidate == token {
        return Some(MatchScore {
            quality: 1_400,
            penalty: 0,
        });
    }

    if candidate.starts_with(token) {
        return Some(MatchScore {
            quality: 1_200,
            penalty: 0,
        });
    }

    if let Some(index) = find_slice(candidate, token, true) {
        return Some(MatchScore {
            quality: 1_000,
            penalty: as_score_index(index),
        });
    }

    if let Some(index) = find_slice(candidate, token, false) {
        return Some(MatchScore {
            quality: 800,
            penalty: as_score_index(index),
        });
    }

    let mut candidate_index = 0;
    let mut gap_penalty = 0;
    for character in token {
        let relative_match = candidate[candidate_index..]
            .iter()
            .position(|candidate_character| candidate_character == character)?;
        gap_penalty += relative_match;
        candidate_index += relative_match + 1;
    }

    Some(MatchScore {
        quality: 500,
        penalty: as_score_index(gap_penalty),
    })
}

fn find_slice(
    candidate: &[char],
    token: &[char],
    require_word_start: bool,
) -> Option<usize> {
    if token.is_empty() || token.len() > candidate.len() {
        return None;
    }

    candidate
        .windows(token.len())
        .enumerate()
        .find_map(|(index, window)| {
            if window != token {
                return None;
            }

            if require_word_start {
                (index > 0 && candidate[index - 1] == ' ').then_some(index - 1)
            } else {
                Some(index)
            }
        })
}

fn as_score_index(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(i32::MAX)
}

fn normalize(value: &str) -> String {
    let mut normalized = String::with_capacity(value.len());
    let mut pending_space = false;

    for character in value.trim().to_lowercase().chars() {
        if character.is_alphanumeric() {
            if pending_space && !normalized.is_empty() {
                normalized.push(' ');
            }
            normalized.push(character);
            pending_space = false;
        } else {
            pending_space = true;
        }
    }

    normalized
}

pub(crate) fn application_identity(entry: &ApplicationEntry) -> String {
    let identity = entry.application_identity();
    let launch = LaunchSpec::new(&entry.launch_target, entry.arguments.as_deref())
        .map_or_else(
            || format!("target:{}", normalize_target(&entry.launch_target)),
            |launch| format!("launch:{}", launch.signature()),
        );
    identity
        .reliable_registered_id()
        .map_or(launch.clone(), |id| format!("registered:{id}:{launch}"))
}

fn normalize_target(value: &str) -> String {
    normalized_launch_target(value).unwrap_or_default()
}
