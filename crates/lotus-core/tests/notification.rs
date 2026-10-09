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
