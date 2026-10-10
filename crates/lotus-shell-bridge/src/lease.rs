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
