use lotus_core::notification::{NotificationCount, count_from_description};

#[test]
fn absent_and_zero_notifications_stay_clear() {
    for text in [
        "",
        "  ",
        "No notifications",
        "  no NOTIFICATIONS  ",
        "0 notifications",
    ] {
        assert_eq!(count_from_description(text), None, "{text}");
    }
}

#[test]
fn numeric_notification_evidence_retains_its_value() {
    for (text, value) in [("3 notifications", 3), ("27 unread messages", 27)] {
        assert_eq!(
            count_from_description(text),
            Some(NotificationCount {
                value,
                is_lower_bound: false
            })
        );
    }
}

#[test]
fn capped_counts_are_explicit_lower_bounds() {
    assert_eq!(
        count_from_description("10+ notifications"),
        Some(NotificationCount {
            value: 10,
            is_lower_bound: true
        }),
    );
}

#[test]
fn unnumbered_or_overflowing_descriptions_do_not_claim_an_exact_count() {
    for text in ["New notifications", "4294967296 notifications"] {
        assert_eq!(
            count_from_description(text),
            Some(NotificationCount {
                value: 1,
                is_lower_bound: true
            }),
        );
    }
}

fn source(
    id: &str,
    count: u32,
    lower_bound: bool,
) -> lotus_core::notification::NotificationSource {
    lotus_core::notification::NotificationSource {
        display_name: "Chat".into(),
        app_user_model_id: id.into(),
        package_family_name: String::new(),
        count,
        count_is_lower_bound: lower_bound,
    }
}

#[test]
fn mirrored_taskbars_supply_one_observation_per_application() {
    use lotus_core::notification::consolidate_sources;
    let merged =
        consolidate_sources(vec![source("Slack", 8, false), source("Slack", 8, false)]);
    assert_eq!(merged, vec![source("Slack", 8, false)]);
}

#[test]
fn merged_taskbar_evidence_keeps_the_strongest_count_and_exactness() {
    use lotus_core::notification::consolidate_sources;
    for reversed in [false, true] {
        for (first, second, expected) in [
            ((8, true), (8, false), (8, false)),
            ((2, false), (8, true), (8, true)),
            ((8, false), (2, true), (8, false)),
        ] {
            let mut observations = vec![
                source("Slack", first.0, first.1),
                source("Slack", second.0, second.1),
            ];
            if reversed {
                observations.reverse();
            }
            assert_eq!(
                consolidate_sources(observations),
                vec![source("Slack", expected.0, expected.1)]
            );
        }
    }
}

#[test]
fn repeated_identifiers_merge_using_the_existing_application_normalization() {
    use lotus_core::notification::consolidate_sources;
    let mut missing_name = source(" Slack ", 3, true);
    missing_name.display_name.clear();
    let merged = consolidate_sources(vec![missing_name, source("slack", 4, false)]);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].count, 4);
    assert!(!merged[0].count_is_lower_bound);
    assert_eq!(merged[0].display_name, "Chat");
}

#[test]
fn distinct_or_unknown_notification_identities_are_never_merged_by_display_name() {
    use lotus_core::notification::consolidate_sources;
    let mut first_package = source("", 2, false);
    first_package.package_family_name = "package-a".into();
    let mut second_package = first_package.clone();
    second_package.package_family_name = "package-b".into();
    let observations = vec![
        source("chat-a", 2, false),
        source("chat-b", 3, false),
        source("", 4, false),
        source("", 5, false),
        first_package,
        second_package,
    ];
    let merged = consolidate_sources(observations);
    assert_eq!(merged.len(), 6);
    assert_eq!(merged.iter().map(|source| source.count).sum::<u32>(), 18);
}
