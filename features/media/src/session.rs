use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);

/// Identifies one observed session binding, including its controller lifetime.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MediaSessionId(u64);

/// Retains the observed native session while commands cross the worker queue.
pub struct MediaSession<T> {
    id: MediaSessionId,
    value: T,
}

impl<T> MediaSession<T> {
    /// Returns `None` after the process has exhausted its session identities.
    pub fn new(value: T) -> Option<Self> {
        let id = NEXT_SESSION_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .ok()?;
        Some(Self {
            id: MediaSessionId(id),
            value,
        })
    }

    pub const fn id(&self) -> MediaSessionId {
        self.id
    }

    pub const fn value(&self) -> &T {
        &self.value
    }
}

impl<T: PartialEq> MediaSession<T> {
    /// Resolves a command only while its observed binding is still current.
    pub fn resolve(&self, requested: MediaSessionId, current: &T) -> Option<&T> {
        (requested == self.id && *current == self.value).then_some(&self.value)
    }
}
