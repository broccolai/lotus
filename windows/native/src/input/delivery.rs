//! Resolve each action immediately before delivery. Earlier actions in the same
//! drain can reject the sequence or lose ownership during native window creation.

use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use lotus_core::input::{CycleDirection, InputAction};

use super::{DecisionState, Shared, health, lock_decision, mailbox};
use crate::diagnostics::responsiveness::{InputFailOpenReason, METRICS};

pub struct InputActionBatch {
    actions: std::vec::IntoIter<InputAction>,
    cancelled: bool,
    shared: Arc<Shared>,
}

pub enum InputDelivery<'a> {
    BeginSwitcher(CycleDirection, PendingShortcut<'a>),
    CycleSwitcher(i32),
    CommitSwitcher,
    DismissSwitcher,
}

/// A fallible presentation must succeed before it can consume the shortcut.
/// The receipt belongs to this worker and cannot be reused for another action.
#[must_use]
pub struct PendingShortcut<'a> {
    shared: &'a Shared,
    sequence: u64,
}

impl PendingShortcut<'_> {
    #[must_use]
    pub fn claim(self) -> bool {
        claim_sequence(self.shared, self.sequence)
    }

    pub fn reject(self) {
        reject_sequence(self.shared, self.sequence);
    }
}

impl InputActionBatch {
    pub(super) fn drain(
        receiver: &mpsc::Receiver<InputAction>,
        shared: &Arc<Shared>,
    ) -> Self {
        let mut actions = receiver.try_iter().collect::<Vec<_>>();
        // Close the race with producers that observed an already pending wake.
        shared.wake_pending.store(false, Ordering::Release);
        actions.extend(receiver.try_iter());
        mailbox::subtract_depth(&shared.mailbox_depth, actions.len());
        let cancelled = shared.cancelled_sequence.swap(0, Ordering::AcqRel) != 0;

        Self {
            actions: actions.into_iter(),
            cancelled,
            shared: Arc::clone(shared),
        }
    }

    // Borrow the batch exclusively until the presentation has resolved its claim.
    // Eagerly collecting deliveries could commit before a failed begin is rejected.
    pub fn next_delivery(&mut self) -> Option<InputDelivery<'_>> {
        if std::mem::take(&mut self.cancelled) {
            return Some(InputDelivery::DismissSwitcher);
        }
        self.actions
            .find_map(|action| resolve(&self.shared, action))
    }
}

fn resolve(shared: &Shared, action: InputAction) -> Option<InputDelivery<'_>> {
    match action {
        InputAction::AltTabBegin {
            sequence,
            direction,
            captured_at,
        } => Some(InputDelivery::BeginSwitcher(
            direction,
            prepare(shared, sequence, captured_at)?,
        )),
        InputAction::AltTabCyclesPending { sequence } => {
            if !claim_sequence(shared, sequence) {
                return None;
            }
            let delta = mailbox::take_cycles(shared, sequence);
            (delta != 0).then_some(InputDelivery::CycleSwitcher(delta))
        }
        InputAction::AltTabCommit {
            sequence,
            captured_at,
        } => {
            if !claim_sequence(shared, sequence) {
                return None;
            }
            METRICS.record_input_delivery(capture_age(captured_at));
            Some(InputDelivery::CommitSwitcher)
        }
        InputAction::AltTabCancel { sequence } => {
            claim_sequence(shared, sequence).then_some(InputDelivery::DismissSwitcher)
        }
    }
}

fn prepare(
    shared: &Shared,
    sequence: u64,
    captured_at: u64,
) -> Option<PendingShortcut<'_>> {
    if shared.handoff.missed(sequence) {
        let mut decision = lock_decision(shared);
        decision.invalid_before = decision.invalid_before.max(sequence.saturating_add(1));
        decision.claimed_sequence = decision.claimed_sequence.max(sequence);
        mailbox::clear_cycles(shared, sequence);
        return None;
    }
    if !sequence_is_current(shared, &lock_decision(shared), sequence) {
        return None;
    }
    METRICS.record_input_delivery(capture_age(captured_at));
    Some(PendingShortcut { shared, sequence })
}

fn capture_age(captured_at: u64) -> Duration {
    Duration::from_millis(health::tick_count().saturating_sub(captured_at))
}

fn claim_sequence(shared: &Shared, sequence: u64) -> bool {
    let mut decision = lock_decision(shared);
    if !sequence_is_current(shared, &decision, sequence) {
        return false;
    }
    decision.claimed_sequence = decision.claimed_sequence.max(sequence);
    true
}

fn sequence_is_current(shared: &Shared, decision: &DecisionState, sequence: u64) -> bool {
    !shared.stopping.load(Ordering::Acquire)
        && !shared.fail_open.load(Ordering::Acquire)
        && health::cleanup_is_complete(shared)
        && sequence >= decision.invalid_before
}

fn reject_sequence(shared: &Shared, sequence: u64) {
    let mut decision = lock_decision(shared);
    // Native preparation can fail after cleanup has already retired this
    // receipt. Do not invalidate a newer sequence in response to that failure.
    if sequence < decision.invalid_before {
        return;
    }
    decision.invalid_before = sequence.saturating_add(1);
    decision.rejected_sequence = decision.rejected_sequence.max(sequence);
    let _ = health::enter_fail_open(shared, InputFailOpenReason::RejectedSequence);
    let _ = health::request_cleanup_for_sequence(shared, sequence);
    drop(decision);
}
