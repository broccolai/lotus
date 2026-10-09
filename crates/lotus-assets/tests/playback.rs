use std::time::Duration;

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
