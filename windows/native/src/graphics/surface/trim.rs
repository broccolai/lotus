use std::time::{Duration, Instant};

use super::{BUFFER_COUNT, SurfaceSize};

impl SurfaceSize {
    // Nominal BGRA payload only. Driver padding, compositor copies, caches
    // and actual dedicated/shared residency are outside this estimate.
    fn buffer_bytes(self) -> u64 {
        (u64::from(self.width()) * u64::from(self.height()))
            .saturating_mul(4 * u64::from(BUFFER_COUNT))
    }
}

/// One deadline per hidden popup. Repeated hides must not extend its grace period.
#[derive(Default)]
pub struct HiddenSurfaceTrim(Option<Instant>);

impl HiddenSurfaceTrim {
    pub const fn new() -> Self {
        Self(None)
    }

    pub const fn warm_size() -> SurfaceSize {
        SurfaceSize::new(1, 1).expect("warm-up size is nonzero")
    }

    pub fn schedule(&mut self, size: SurfaceSize, now: Instant) {
        // Keep small popups warm. Give ordinary panels a longer reopen
        // window than high-DPI panels with at least 8 MiB of buffers.
        const MIB: u64 = 1024 * 1024;
        let bytes = size.buffer_bytes();
        if bytes < 2 * MIB {
            self.cancel();
            return;
        }
        let delay = if bytes >= 8 * MIB {
            Duration::from_secs(30)
        } else {
            Duration::from_secs(300)
        };
        let at = now + delay;
        self.0 = Some(self.0.map_or(at, |previous| previous.min(at)));
    }

    pub const fn deadline(&self) -> Option<Instant> {
        self.0
    }

    pub fn cancel(&mut self) {
        self.0 = None;
    }

    pub fn take_due(&mut self, now: Instant, visible: bool) -> bool {
        if visible {
            self.cancel();
            return false;
        }
        self.0.take_if(|deadline| now >= *deadline).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_buffers_get_one_grace_period_per_close() {
        let now = Instant::now();
        let mut trim = HiddenSurfaceTrim::new();
        for (side, seconds) in [
            (511, None),
            (512, Some(300)),
            (1023, Some(300)),
            (1024, Some(30)),
        ] {
            let size = SurfaceSize::new(side, side).unwrap();
            trim.schedule(size, now);
            let due = seconds.map(|s| now + Duration::from_secs(s));
            assert_eq!(trim.deadline(), due);
            if let Some(due) = due {
                trim.schedule(size, now + Duration::from_secs(1));
                let before = due.checked_sub(Duration::from_millis(1)).unwrap();
                assert!(!trim.take_due(before, false));
                assert!(trim.take_due(due, false));
                assert!(!trim.take_due(due, false));
            }
        }
    }

    #[test]
    fn reopen_and_warm_buffers_cancel_stale_wakes() {
        let now = Instant::now();
        let later = now + Duration::from_secs(60);
        let large = SurfaceSize::new(1920, 1080).unwrap();
        assert_eq!(large.buffer_bytes(), 16_588_800);
        let mut trim = HiddenSurfaceTrim::new();
        trim.schedule(large, now);
        trim.cancel();
        trim.schedule(large, later);
        assert!(!trim.take_due(later, false));
        assert!(!trim.take_due(later + Duration::from_secs(31), true));
        assert_eq!(trim.deadline(), None);
        trim.schedule(large, now);
        trim.schedule(HiddenSurfaceTrim::warm_size(), later);
        assert_eq!(trim.deadline(), None);
    }
}
