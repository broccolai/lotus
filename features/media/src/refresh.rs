use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Each binding owns its invalidation flag. A late callback from a retired
/// session can wake the worker but cannot invalidate the new track.
pub struct MediaMetadata<T> {
    changed: Arc<AtomicBool>,
    cached: Option<T>,
    retry: Option<Instant>,
}

impl<T> Default for MediaMetadata<T> {
    fn default() -> Self {
        Self {
            changed: Arc::new(AtomicBool::new(true)),
            cached: None,
            retry: None,
        }
    }
}

impl<T> MediaMetadata<T> {
    pub fn change_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.changed)
    }

    pub fn is_invalidated(&self) -> bool {
        self.changed.load(Ordering::Acquire)
    }

    pub fn retry_in(&self) -> Option<Duration> {
        self.retry
            .map(|due| due.saturating_duration_since(Instant::now()))
    }

    /// Only an actual properties change invalidates a known track. Give each
    /// change one delayed retry for missing properties or incomplete artwork.
    pub fn refresh(
        &mut self,
        reconcile: bool,
        read: impl FnOnce() -> Option<(T, bool)>,
    ) -> Option<&T> {
        let changed = self.changed.swap(false, Ordering::AcqRel);
        if changed {
            self.cached = None;
        } else if self
            .retry_in()
            .map_or(!reconcile, |remaining| !remaining.is_zero())
        {
            return self.cached.as_ref();
        }

        self.retry = None;
        let incomplete = if let Some((metadata, retry_artwork)) = read() {
            self.cached = Some(metadata);
            retry_artwork
        } else {
            true
        };
        if changed && incomplete {
            self.retry = Some(Instant::now() + Duration::from_millis(500));
        }
        self.cached.as_ref()
    }
}
