mod compose;
use std::cmp::Reverse;
use std::collections::HashSet;

pub use compose::compose_catalog;
use lotus_core::application::{ApplicationEntry, LaunchSpec, normalized_launch_target};

use crate::usage::{SearchUsage, UsageRank};

#[derive(Clone, Debug, Default)]
pub struct SearchCatalog {
    entries: Vec<CatalogEntry>,
    default_order: Vec<usize>,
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
                // Keep the old English query alongside the native localized name.
                alias: compose::is_windows_settings(&entry)
                    .then(|| normalize(compose::WINDOWS_SETTINGS_NAME).chars().collect()),
                sort_name: entry.name.to_lowercase(),
                entry,
                ordinal,
                usage: UsageRank::default(),
            });
        }

        let default_order = catalog
            .iter()
            .filter(|entry| !entry.entry.hidden_until_search)
            .map(|entry| entry.ordinal)
            .collect();
        Self {
            entries: catalog,
            default_order,
        }
    }

    pub fn entries_for_management(&self) -> impl Iterator<Item = &ApplicationEntry> {
        self.entries.iter().map(|candidate| &candidate.entry)
    }

    pub(crate) fn update_usage(&mut self, usage: &SearchUsage) {
        for candidate in &mut self.entries {
            candidate.usage = usage.rank(&candidate.entry);
        }
        self.default_order.sort_unstable_by_key(|&index| {
            (Reverse(self.entries[index].usage.weight("")), index)
        });
    }

    pub(crate) fn entry(&self, ordinal: usize) -> &ApplicationEntry {
        &self.entries[ordinal].entry
    }

    /// Ordinals refer only to this immutable ordering. Ranking never moves entries.
    pub(crate) fn ranked_indices(&self, query: &str) -> Vec<usize> {
        let normalized_query = normalize(query);
        if normalized_query.is_empty() {
            return self.default_order.clone();
        }
        let full_query = normalized_query.chars().collect::<Vec<_>>();
        let query_tokens = full_query.split(|&ch| ch == ' ').collect::<Vec<_>>();
        let mut ranked = self
            .entries
            .iter()
            .filter_map(|candidate| {
                let name =
                    score(&candidate.normalized_name_chars, &full_query, &query_tokens);
                let Some(alias) = &candidate.alias else {
                    return name.map(|score| (candidate, score));
                };
                // A weak localized match must not mask a stronger alias.
                name.into_iter()
                    .chain(score(alias, &full_query, &query_tokens))
                    .max_by_key(|s| (!s.fuzzy, s.quality, Reverse(s.penalty)))
                    .map(|score| (candidate, score))
            })
            .collect::<Vec<_>>();

        // Scattered letters are useful for abbreviations when no direct match exists.
        if ranked.iter().any(|(_, score)| !score.fuzzy) {
            ranked.retain(|(_, score)| !score.fuzzy);
        }
        ranked.sort_by(|(left, left_score), (right, right_score)| {
            let priority = |candidate: &CatalogEntry, score: &MatchScore| {
                let (learned, frequency, recent) =
                    candidate.usage.weight(&normalized_query);
                Reverse((
                    score.quality == i32::MAX,
                    learned,
                    score.quality,
                    frequency,
                    recent,
                ))
            };
            priority(left, left_score)
                .cmp(&priority(right, right_score))
                .then_with(|| Reverse(left.entry.source).cmp(&Reverse(right.entry.source)))
                .then_with(|| left_score.penalty.cmp(&right_score.penalty))
                .then_with(|| left.sort_name.cmp(&right.sort_name))
                .then_with(|| left.entry.name.cmp(&right.entry.name))
                .then_with(|| left.entry.launch_target.cmp(&right.entry.launch_target))
        });

        ranked
            .into_iter()
            .map(|(candidate, _)| candidate.ordinal)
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
    alias: Option<Box<[char]>>,
    sort_name: String,
    ordinal: usize,
    usage: UsageRank,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct MatchScore {
    fuzzy: bool,
    quality: i32,
    penalty: i32,
}

fn score(
    candidate: &[char],
    full_query: &[char],
    query_tokens: &[&[char]],
) -> Option<MatchScore> {
    if candidate == full_query {
        return Some(MatchScore {
            fuzzy: false,
            quality: i32::MAX,
            penalty: 0,
        });
    }
    // Keep a typed phrase ahead of shorter, reordered or scattered words.
    if query_tokens.len() > 1 && candidate.starts_with(full_query) {
        return Some(MatchScore {
            fuzzy: false,
            quality: i32::MAX - 1,
            penalty: as_score_index(candidate.len()),
        });
    }
    let mut fuzzy = false;
    let mut quality = 0;
    let mut penalty = 0;
    for token in query_tokens {
        let token = score_token(candidate, token)?;
        fuzzy |= token.fuzzy;
        quality += token.quality;
        penalty += token.penalty;
    }

    penalty += i32::try_from(candidate.len()).unwrap_or(i32::MAX);
    Some(MatchScore {
        fuzzy,
        quality,
        penalty,
    })
}

fn score_token(candidate: &[char], token: &[char]) -> Option<MatchScore> {
    if candidate.starts_with(token) {
        return Some(MatchScore {
            fuzzy: false,
            quality: 1_200,
            penalty: 0,
        });
    }

    // A later word prefix outranks an earlier substring. Remember the first
    // substring while looking for a word boundary instead of scanning twice.
    // Even a fuzzy match needs room for the entire token after its first letter.
    let (&first, rest) = token.split_first()?;
    let last_start = candidate.len().checked_sub(token.len())?;
    let start = candidate[..=last_start]
        .iter()
        .position(|&ch| ch == first)?;
    let mut substring = None;
    for (offset, window) in candidate[start..].windows(token.len()).enumerate() {
        if window[0] != first || window != token {
            continue;
        }
        let index = start + offset;
        if index > 0 && candidate[index - 1] == ' ' {
            return Some(MatchScore {
                fuzzy: false,
                quality: 1_000,
                penalty: as_score_index(index - 1),
            });
        }
        substring.get_or_insert(index);
    }
    if let Some(index) = substring {
        return Some(MatchScore {
            fuzzy: false,
            quality: 800,
            penalty: as_score_index(index),
        });
    }

    let mut candidate_index = start + 1;
    let mut gap_penalty = start;
    for character in rest {
        let relative_match = candidate[candidate_index..]
            .iter()
            .position(|candidate_character| candidate_character == character)?;
        gap_penalty += relative_match;
        candidate_index += relative_match + 1;
    }

    Some(MatchScore {
        fuzzy: true,
        quality: 500,
        penalty: as_score_index(gap_penalty),
    })
}

fn as_score_index(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(i32::MAX)
}

pub(super) fn normalize(value: &str) -> String {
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
    match identity.reliable_registered_id() {
        Some(id) => format!("registered:{id}:{launch}"),
        None => launch,
    }
}

pub(crate) fn normalize_target(value: &str) -> String {
    normalized_launch_target(value).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_follow_successful_choices_but_exact_names_still_win() {
        let editor = ApplicationEntry::new("Code Editor", "editor.exe", None);
        let studio = ApplicationEntry::new("Studio Code", "studio.exe", None);
        let mut history = SearchUsage::from_json(
            r#"{"entries":[{"target":"editor.exe","launches":99,"lastUsed":1}]}"#,
        )
        .unwrap();
        let first = |history: &SearchUsage, query: &str, exact: bool| {
            let mut entries = vec![editor.clone(), studio.clone()];
            if exact {
                entries.push(ApplicationEntry::new("Co", "co.exe", None));
            }
            let mut catalog = SearchCatalog::new(entries);
            catalog.update_usage(history);
            catalog.ranked_indices(query)[0]
        };
        assert_eq!(first(&history, "co", false), 0);
        history.record_launch(&studio, "CO");
        let mut history = SearchUsage::from_json(&history.to_json().unwrap()).unwrap();
        assert_eq!(first(&history, "co", false), 1);
        assert_eq!(first(&history, "cod", false), 0);
        assert_eq!(first(&history, "co", true), 2);
        history.record_launch(&editor, "co");
        assert_eq!(first(&history, "co", false), 0);
        history.record_launch(&editor, "unrelated");
        assert!(!history.to_json().unwrap().contains("unrelated"));
    }
}
