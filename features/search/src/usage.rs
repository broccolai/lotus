use std::collections::BTreeMap;

use lotus_core::application::ApplicationEntry;
use serde::{Deserialize, Serialize};

use crate::catalog::normalize_target;

mod store;
mod writer;
pub use store::SearchUsageStore;
pub use writer::SearchUsageWriter;

const MAX_USAGE_ENTRIES: usize = 64;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SearchUsage {
    sequence: u64,
    entries: Vec<SearchUsageEntry>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchUsageEntry {
    target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    arguments: Option<String>,
    launches: u32,
    last_used: u64,
}

impl SearchUsage {
    pub fn from_json(source: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str::<Self>(source).map(Self::normalized)
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn record_launch(&mut self, entry: &ApplicationEntry) -> bool {
        let target = normalize_target(&entry.launch_target);
        let arguments = normalized_arguments(entry.arguments.as_deref());
        if target.is_empty() {
            return false;
        }
        self.sequence = self.sequence.saturating_add(1);
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.target == target && entry.arguments == arguments)
        {
            entry.launches = entry.launches.saturating_add(1);
            entry.last_used = self.sequence;
            return true;
        }
        if self.entries.len() >= MAX_USAGE_ENTRIES
            && let Some((index, _)) = self
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, entry)| (entry.launches, entry.last_used))
        {
            self.entries.swap_remove(index);
        }
        self.entries.push(SearchUsageEntry {
            target,
            arguments,
            launches: 1,
            last_used: self.sequence,
        });
        true
    }

    pub(super) fn rank(&self, entry: &ApplicationEntry) -> UsageRank {
        if self.entries.is_empty() {
            return UsageRank::default();
        }
        let target = normalize_target(&entry.launch_target);
        let arguments = normalized_arguments(entry.arguments.as_deref());
        self.entries
            .iter()
            .find(|entry| entry.target == target && entry.arguments == arguments)
            .map_or(UsageRank::default(), |entry| UsageRank {
                launches: entry.launches,
                last_used: entry.last_used,
            })
    }

    fn normalized(mut self) -> Self {
        let mut entries = BTreeMap::<(String, Option<String>), SearchUsageEntry>::new();

        for entry in self.entries {
            let target = normalize_target(&entry.target);
            let arguments = normalized_arguments(entry.arguments.as_deref());
            if target.is_empty() {
                continue;
            }

            entries
                .entry((target.clone(), arguments.clone()))
                .and_modify(|current| {
                    current.launches = current.launches.saturating_add(entry.launches);
                    current.last_used = current.last_used.max(entry.last_used);
                })
                .or_insert(SearchUsageEntry {
                    target,
                    arguments,
                    launches: entry.launches,
                    last_used: entry.last_used,
                });
        }

        let mut entries = entries.into_values().collect::<Vec<_>>();
        entries.sort_unstable_by(|left, right| {
            right
                .launches
                .cmp(&left.launches)
                .then_with(|| right.last_used.cmp(&left.last_used))
                .then_with(|| left.target.cmp(&right.target))
                .then_with(|| left.arguments.cmp(&right.arguments))
        });
        entries.truncate(MAX_USAGE_ENTRIES);

        self.sequence = self.sequence.max(
            entries
                .iter()
                .map(|entry| entry.last_used)
                .max()
                .unwrap_or_default(),
        );
        self.entries = entries;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct UsageRank {
    launches: u32,
    last_used: u64,
}

fn normalized_arguments(arguments: Option<&str>) -> Option<String> {
    arguments
        .map(str::trim)
        .filter(|arguments| !arguments.is_empty())
        .map(str::to_owned)
}
