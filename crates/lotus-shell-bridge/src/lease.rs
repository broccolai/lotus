use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};

const ACTIVE: u64 = 1;

/// Configuration writers are serialized by the cleanup worker's guard. Readers
/// never wait for that guard, and cancellation can invalidate a writer at any point.
pub(crate) struct PlacementLease {
    state: AtomicU64,
    anchor: AtomicIsize,
    deadline: AtomicU64,
}

#[derive(Clone, Copy)]
pub(crate) struct ConfigurationTicket(u64);

#[derive(Clone, Copy)]
pub(crate) struct LeaseSnapshot {
    state: u64,
    pub(crate) anchor: isize,
}

impl PlacementLease {
    pub(crate) const fn new() -> Self {
        Self {
            state: AtomicU64::new(0),
            anchor: AtomicIsize::new(0),
            deadline: AtomicU64::new(0),
        }
    }

    pub(crate) fn begin_configuration(&self) -> ConfigurationTicket {
        ConfigurationTicket(self.advance_generation())
    }

    pub(crate) fn cancel(&self) {
        self.advance_generation();
    }

    fn advance_generation(&self) -> u64 {
        let previous = self
            .state
            .try_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                Some((state & !ACTIVE).wrapping_add(2))
            })
            .expect("generation updates are unconditional");
        (previous & !ACTIVE).wrapping_add(2)
    }

    pub(crate) fn publish(
        &self,
        ticket: ConfigurationTicket,
        anchor: isize,
        deadline: u64,
    ) -> bool {
        if self.state.load(Ordering::Acquire) != ticket.0 {
            return false;
        }
        // Acquiring a new payload also observes its writer's preceding generation
        // change, so the reader's final state check rejects a mixed snapshot.
        self.anchor.store(anchor, Ordering::Release);
        self.deadline.store(deadline, Ordering::Release);
        self.state
            .compare_exchange(
                ticket.0,
                ticket.0 | ACTIVE,
                Ordering::Release,
                Ordering::Acquire,
            )
            .is_ok()
    }

    pub(crate) fn snapshot(&self, now: u64) -> Option<LeaseSnapshot> {
        let state = self.state.load(Ordering::Acquire);
        if state & ACTIVE == 0 {
            return None;
        }
        let snapshot = LeaseSnapshot {
            state,
            anchor: self.anchor.load(Ordering::Acquire),
        };
        let deadline = self.deadline.load(Ordering::Acquire);
        if self.state.load(Ordering::Acquire) != state {
            return None;
        }
        if now > deadline {
            self.retire(snapshot);
            return None;
        }
        Some(snapshot)
    }

    pub(crate) fn is_current(&self, snapshot: LeaseSnapshot, now: u64) -> bool {
        self.snapshot(now)
            .is_some_and(|current| current.state == snapshot.state)
    }

    fn retire(&self, snapshot: LeaseSnapshot) {
        // An old reader must not expire a configuration published after its read.
        let _ = self.state.compare_exchange(
            snapshot.state,
            snapshot.state & !ACTIVE,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    pub(crate) fn deadline(&self) -> u64 {
        let state = self.state.load(Ordering::Acquire);
        let deadline = self.deadline.load(Ordering::Acquire);
        if state & ACTIVE != 0 && self.state.load(Ordering::Acquire) == state {
            deadline
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_prevents_a_finishing_configuration_from_reactivating() {
        let lease = PlacementLease::new();
        let ticket = lease.begin_configuration();
        lease.cancel();
        assert!(!lease.publish(ticket, 42, 100));
        assert!(lease.snapshot(1).is_none());
        assert_eq!(lease.deadline(), 0);
    }

    #[test]
    fn an_old_expiry_cannot_retire_a_renewed_lease() {
        let lease = PlacementLease::new();
        assert!(lease.publish(lease.begin_configuration(), 42, 100));
        let old = lease.snapshot(100).unwrap();
        assert!(lease.publish(lease.begin_configuration(), 99, 200));
        lease.retire(old);
        assert_eq!(lease.snapshot(150).unwrap().anchor, 99);
        assert!(!lease.is_current(old, 150));
        assert_eq!(lease.deadline(), 200);
    }

    #[test]
    fn a_superseded_writer_cannot_replace_current_coordinates() {
        let lease = PlacementLease::new();
        let old = lease.begin_configuration();
        assert!(lease.publish(lease.begin_configuration(), 99, 200));
        assert!(!lease.publish(old, 42, 100));
        assert_eq!(lease.snapshot(150).unwrap().anchor, 99);
        assert_eq!(lease.deadline(), 200);
    }

    #[test]
    fn preparing_a_new_anchor_invalidates_existing_readers() {
        let lease = PlacementLease::new();
        assert!(lease.publish(lease.begin_configuration(), 42, 100));
        let old = lease.snapshot(1).unwrap();
        let next = lease.begin_configuration();
        assert!(!lease.is_current(old, 1));
        assert!(lease.snapshot(1).is_none());
        assert_eq!(lease.deadline(), 0);
        assert!(lease.publish(next, 99, 200));
        assert_eq!(lease.snapshot(1).unwrap().anchor, 99);
    }

    #[test]
    fn expired_placement_stops_and_a_new_generation_can_resume() {
        let lease = PlacementLease::new();
        assert!(lease.publish(lease.begin_configuration(), 42, 100));
        assert!(lease.snapshot(101).is_none());
        assert_eq!(lease.deadline(), 0);
        assert!(lease.publish(lease.begin_configuration(), 99, 200));
        assert_eq!(lease.snapshot(150).unwrap().anchor, 99);
    }

    #[test]
    fn zero_coordinates_are_valid_and_cancellation_invalidates_a_snapshot() {
        let lease = PlacementLease::new();
        assert!(lease.publish(lease.begin_configuration(), 0, 100));
        let snapshot = lease.snapshot(100).unwrap();
        assert_eq!(snapshot.anchor, 0);
        assert!(lease.is_current(snapshot, 100));
        lease.cancel();
        assert!(!lease.is_current(snapshot, 100));
        assert_eq!(lease.deadline(), 0);
    }
}
