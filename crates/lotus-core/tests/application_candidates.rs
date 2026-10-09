use lotus_core::application::{ApplicationCandidates, ApplicationKey};

#[test]
fn repeated_catalog_evidence_remains_unique() {
    let mut candidates = ApplicationCandidates::new(3);
    candidates.insert(3);
    candidates.insert(3);
    assert_eq!(candidates.unique(), Some(&3));
    assert_eq!(candidates.count(), 1);
}

#[test]
fn ambiguous_catalog_evidence_counts_distinct_applications() {
    let mut candidates = ApplicationCandidates::new(3);
    for position in [8, 3, 8, 12, 8, 3, 12] {
        candidates.insert(position);
    }
    assert_eq!(candidates.unique(), None);
    assert_eq!(candidates.count(), 3);
}

#[test]
fn repeated_pin_associations_count_application_identity_once() {
    let first = ApplicationKey::Registered("first".into());
    let second = ApplicationKey::Registered("second".into());
    let mut candidates = ApplicationCandidates::new(first.clone());
    for key in [second.clone(), first, second] {
        candidates.insert(key);
    }
    assert_eq!(candidates.unique(), None);
    assert_eq!(candidates.count(), 2);
}
