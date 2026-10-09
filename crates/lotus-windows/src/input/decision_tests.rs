use super::*;

#[test]
fn validating_preparation_does_not_acknowledge_a_shortcut() {
    let shared = Arc::new(Shared::new());
    let batch = InputActionBatch {
        actions: Vec::new(),
        cancelled_sequence: None,
        shared: Arc::clone(&shared),
    };
    assert!(batch.is_current(1));
    assert_eq!(lock_decision(&shared).claimed_sequence, 0);
    shared.cleanup_requested_epoch.store(1, Ordering::Release);
    assert!(!batch.is_current(1));
    assert!(!batch.claim(1));
    assert_eq!(lock_decision(&shared).claimed_sequence, 0);
}

#[test]
fn a_prepared_presentation_cannot_claim_a_retired_sequence() {
    let shared = Arc::new(Shared::new());
    let batch = InputActionBatch {
        actions: Vec::new(),
        cancelled_sequence: None,
        shared: Arc::clone(&shared),
    };
    assert!(batch.is_current(1));
    lock_decision(&shared).invalid_before = 2;
    assert!(!batch.claim(1));
    assert_eq!(lock_decision(&shared).claimed_sequence, 0);
    assert!(batch.claim(2));
    assert_eq!(lock_decision(&shared).claimed_sequence, 2);
}
