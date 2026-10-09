use std::collections::BTreeMap;

use crate::application::{ApplicationKey, normalized_value};
use crate::dock::DockItem;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NotificationSource {
    pub display_name: String,
    pub app_user_model_id: String,
    pub package_family_name: String,
    pub count: u32,
    pub count_is_lower_bound: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NotificationCount {
    pub value: u32,
    pub is_lower_bound: bool,
}

/// Merge repeated taskbar observations of the same registered application.
/// A mirrored badge is one observation, so preserve its strongest count rather
/// than adding monitor replicas. At equal values, exact evidence wins.
pub fn consolidate_sources(sources: Vec<NotificationSource>) -> Vec<NotificationSource> {
    let mut known = BTreeMap::<_, NotificationSource>::new();
    let mut anonymous = Vec::new();
    for source in sources {
        let identity = (
            normalized_value(&source.app_user_model_id),
            normalized_value(&source.package_family_name),
        );
        if identity == (None, None) {
            anonymous.push(source);
            continue;
        }
        known
            .entry(identity)
            .and_modify(|previous| {
                if source.count > previous.count {
                    previous.count = source.count;
                    previous.count_is_lower_bound = source.count_is_lower_bound;
                } else if source.count == previous.count {
                    previous.count_is_lower_bound &= source.count_is_lower_bound;
                }
                if previous.display_name.is_empty() {
                    previous.display_name.clone_from(&source.display_name);
                }
            })
            .or_insert(source);
    }
    known.into_values().chain(anonymous).collect()
}

/// Extracts taskbar evidence without inventing an exact count for unnumbered text.
pub fn count_from_description(description: &str) -> Option<NotificationCount> {
    let description = description.trim();
    if description.is_empty() || description.eq_ignore_ascii_case("no notifications") {
        return None;
    }
    let number = description
        .split(|character: char| !character.is_ascii_digit())
        .find(|part| !part.is_empty())
        .and_then(|part| part.parse::<u32>().ok());
    match number {
        Some(0) => None,
        Some(value) => Some(NotificationCount {
            value,
            is_lower_bound: description.contains('+'),
        }),
        None => Some(NotificationCount {
            value: 1,
            is_lower_bound: true,
        }),
    }
}

pub fn count_for_item(
    item: &DockItem,
    sources: &[NotificationSource],
    disabled_apps: &[String],
    mut identifier_key: impl FnMut(&str) -> Option<ApplicationKey>,
) -> NotificationCount {
    if disabled_apps
        .iter()
        .filter_map(|disabled| identifier_key(disabled))
        .any(|disabled| disabled == item.application_key)
    {
        return NotificationCount::default();
    }

    sources
        .iter()
        .filter(|source| {
            identifier_key(&source.app_user_model_id)
                .or_else(|| identifier_key(&source.package_family_name))
                .as_ref()
                == Some(&item.application_key)
        })
        .fold(NotificationCount::default(), |total, source| {
            NotificationCount {
                value: total.value.saturating_add(source.count),
                is_lower_bound: total.is_lower_bound || source.count_is_lower_bound,
            }
        })
}
