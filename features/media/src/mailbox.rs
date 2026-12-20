use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{MediaSessionId, MediaSnapshot};

const ENABLED: u64 = 1;
const STOPPED: u64 = 2;
const GENERATION_STEP: u64 = 4;

#[derive(Debug)]
pub struct MediaSessionSnapshot {
    pub session: MediaSessionId,
    pub snapshot: MediaSnapshot,
}

#[derive(Debug)]
pub enum MediaEvent {
    Snapshot(Option<MediaSessionSnapshot>),
    Unavailable(String),
}

/// Captured before a foreign operation; its result belongs to this configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MediaWorkerState(u64);

impl MediaWorkerState {
    pub const fn is_enabled(self) -> bool {
        self.0 & ENABLED != 0 && self.0 & STOPPED == 0
    }

    pub const fn is_stopped(self) -> bool {
        self.0 & STOPPED != 0
    }
}

/// One worker survives feature toggles. Configuration never waits for a foreign
/// operation, and the UI retains only the latest observation of that generation.
pub struct MediaMailbox {
    state: AtomicU64,
    latest: Mutex<Option<(MediaWorkerState, MediaEvent)>>,
}

impl MediaMailbox {
    pub const fn new(enabled: bool) -> Self {
        Self {
            state: AtomicU64::new(
                GENERATION_STEP
                    | if enabled {
                        ENABLED
                    } else {
                        0
                    },
            ),
            latest: Mutex::new(None),
        }
    }

    pub fn state(&self) -> MediaWorkerState {
        MediaWorkerState(self.state.load(Ordering::Acquire))
    }

    pub fn set_enabled(&self, enabled: bool) -> bool {
        self.state
            .try_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                if state & STOPPED != 0 || (state & ENABLED != 0) == enabled {
                    return None;
                }
                Some(
                    (state & !3).wrapping_add(GENERATION_STEP)
                        | if enabled {
                            ENABLED
                        } else {
                            0
                        },
                )
            })
            .is_ok()
    }

    pub fn stop(&self) {
        self.state.fetch_or(STOPPED, Ordering::AcqRel);
    }

    pub fn accepts(&self, state: MediaWorkerState) -> bool {
        state.is_enabled() && state == self.state()
    }

    pub fn publish(&self, state: MediaWorkerState, event: MediaEvent) -> bool {
        let Ok(mut latest) = self.latest.lock() else {
            return false;
        };
        if !self.accepts(state) {
            return false;
        }
        *latest = Some((state, event));
        true
    }

    pub fn take(&self) -> Option<MediaEvent> {
        let (state, event) = self.latest.lock().ok()?.take()?;
        self.accepts(state).then_some(event)
    }
}
