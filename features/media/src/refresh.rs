use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaRefresh {
    Playback,
    Properties,
}

/// Coalesces callbacks without losing a properties change behind a playback event.
#[derive(Default)]
pub struct MediaRefreshRequests {
    pending: AtomicU8,
}

impl MediaRefreshRequests {
    /// Returns whether the worker needs a new wake command.
    pub fn request(&self, refresh: MediaRefresh) -> bool {
        let flag = match refresh {
            MediaRefresh::Playback => 1,
            MediaRefresh::Properties => 2,
        };
        self.pending.fetch_or(flag, Ordering::AcqRel) == 0
    }

    /// Requests arriving after this call belong to the next refresh.
    pub fn take(&self) -> Option<MediaRefresh> {
        match self.pending.swap(0, Ordering::AcqRel) {
            0 => None,
            pending if pending & 2 != 0 => Some(MediaRefresh::Properties),
            _ => Some(MediaRefresh::Playback),
        }
    }
}
