use std::time::{Duration, Instant};

use lotus_assets::{MascotAnimation, MascotFrame, MascotLoopCount, MascotPlayback};
use lotus_ui::icon::RasterIcon;

fn animation(loop_count: MascotLoopCount, frames: usize) -> MascotAnimation {
    MascotAnimation {
        frames: (0..frames)
            .map(|index| MascotFrame {
                icon: RasterIcon::new(
                    format!("frame-{index}"),
                    1,
                    1,
                    vec![u8::try_from(index).unwrap(), 0, 0, 255],
                )
                .unwrap(),
                delay: Duration::from_millis(20 + u64::try_from(index).unwrap()),
            })
            .collect(),
        loop_count,
    }
}

#[test]
fn finite_playback_keeps_the_last_frame_and_stops_scheduling() {
    let mut playback =
        MascotPlayback::new(animation(MascotLoopCount::Finite(2), 3)).unwrap();
    for expected in [0, 1, 2, 0, 1] {
        assert_eq!(playback.current_frame().icon.pixels()[0], expected);
        assert!(playback.advance());
    }
    assert_eq!(playback.current_frame().icon.pixels()[0], 2);
    assert_eq!(playback.delay(), Some(Duration::from_millis(22)));
    assert!(!playback.advance());
    assert_eq!(playback.delay(), None);
    assert_eq!(playback.current_frame().icon.pixels()[0], 2);
    assert!(!playback.advance());
    assert_eq!(playback.current_frame().icon.pixels()[0], 2);
}

#[test]
fn infinite_playback_wraps_with_the_current_frames_delay() {
    let mut playback =
        MascotPlayback::new(animation(MascotLoopCount::Infinite, 2)).unwrap();
    for _ in 0..100 {
        assert_eq!(playback.current_frame().icon.pixels()[0], 0);
        assert_eq!(playback.delay(), Some(Duration::from_millis(20)));
        assert!(playback.advance());
        assert_eq!(playback.current_frame().icon.pixels()[0], 1);
        assert_eq!(playback.delay(), Some(Duration::from_millis(21)));
        assert!(playback.advance());
    }
}

#[test]
fn a_single_frame_finishes_after_its_delay() {
    let mut playback =
        MascotPlayback::new(animation(MascotLoopCount::Finite(1), 1)).unwrap();
    assert_eq!(playback.delay(), Some(Duration::from_millis(20)));
    assert!(!playback.advance());
    assert_eq!(playback.delay(), None);
    assert_eq!(playback.current_frame().icon.pixels()[0], 0);
}

#[test]
fn empty_and_zero_playthrough_animations_have_no_playback() {
    assert!(MascotPlayback::new(animation(MascotLoopCount::Infinite, 0)).is_none());
    assert!(MascotPlayback::new(animation(MascotLoopCount::Finite(0), 2)).is_none());
}

#[test]
fn presentation_refreshes_keep_the_frame_deadline_and_reject_early_ticks() {
    let mut playback =
        MascotPlayback::new(animation(MascotLoopCount::Infinite, 2)).unwrap();
    let now = Instant::now();
    let deadline = now + Duration::from_millis(20);
    assert_eq!(playback.deadline(true, now), Some(deadline));
    assert_eq!(
        playback.deadline(true, now + Duration::from_millis(15)),
        Some(deadline)
    );
    assert!(!playback.advance_if_due(now + Duration::from_millis(19)));
    assert_eq!(playback.current_frame().icon.pixels()[0], 0);
    assert!(playback.advance_if_due(deadline));
    assert_eq!(playback.current_frame().icon.pixels()[0], 1);
    assert_eq!(
        playback.deadline(true, deadline),
        Some(deadline + Duration::from_millis(21))
    );
}

#[test]
fn paused_playback_rejects_old_ticks_and_resumes_with_a_full_frame_delay() {
    let mut playback =
        MascotPlayback::new(animation(MascotLoopCount::Infinite, 2)).unwrap();
    let now = Instant::now();
    let old_deadline = playback.deadline(true, now).unwrap();
    assert_eq!(playback.deadline(false, now), None);
    assert!(!playback.advance_if_due(old_deadline));
    let resumed = old_deadline + Duration::from_secs(10);
    assert_eq!(
        playback.deadline(true, resumed),
        Some(resumed + Duration::from_millis(20))
    );
    assert!(!playback.advance_if_due(resumed));
    assert_eq!(playback.current_frame().icon.pixels()[0], 0);
}

#[test]
fn replacement_playback_rejects_a_queued_deadline_even_with_identical_delays() {
    let now = Instant::now();
    let mut old = MascotPlayback::new(animation(MascotLoopCount::Infinite, 2)).unwrap();
    let old_deadline = old.deadline(true, now).unwrap();
    let mut replacement =
        MascotPlayback::new(animation(MascotLoopCount::Infinite, 2)).unwrap();
    assert!(!replacement.advance_if_due(old_deadline));
    let replaced = now + Duration::from_millis(19);
    let new_deadline = replacement.deadline(true, replaced).unwrap();
    assert!(!replacement.advance_if_due(old_deadline));
    assert_eq!(replacement.current_frame().icon.pixels()[0], 0);
    assert!(replacement.advance_if_due(new_deadline));
}

#[test]
fn late_and_duplicate_ticks_do_not_skip_newly_displayed_frames() {
    let mut playback =
        MascotPlayback::new(animation(MascotLoopCount::Infinite, 3)).unwrap();
    let now = Instant::now();
    playback.deadline(true, now);
    let delayed = now + Duration::from_secs(3);
    assert!(playback.advance_if_due(delayed));
    assert!(!playback.advance_if_due(delayed));
    assert!(!playback.advance_if_due(delayed + Duration::from_millis(20)));
    assert_eq!(playback.current_frame().icon.pixels()[0], 1);
    assert!(playback.advance_if_due(delayed + Duration::from_millis(21)));
    assert_eq!(playback.current_frame().icon.pixels()[0], 2);
}

#[test]
fn timed_finite_playback_retains_its_last_frame_without_rearming() {
    let mut playback =
        MascotPlayback::new(animation(MascotLoopCount::Finite(1), 2)).unwrap();
    let now = Instant::now();
    let first = playback.deadline(true, now).unwrap();
    assert!(playback.advance_if_due(first));
    let last = playback.deadline(true, first).unwrap();
    assert!(!playback.advance_if_due(last));
    assert_eq!(playback.current_frame().icon.pixels()[0], 1);
    assert_eq!(playback.deadline(true, last), None);
    assert!(!playback.advance_if_due(last + Duration::from_secs(1)));
}
