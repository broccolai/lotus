use lotus_ui::frame::{FrameOutcome, FramePass, FrameTrigger, ScheduledSurface};
use lotus_ui::geometry::DpiScale;
use lotus_ui::icon::{RasterIcon, RasterIconError};
use lotus_ui::theme::{Color, Theme};

#[test]
fn luminance_linearizes_srgb_channels() {
    let gray = Color::rgb(128, 128, 128);
    assert!((gray.relative_luminance() - 0.215_860_5).abs() < 0.000_001);
}

#[test]
fn accent_text_chooses_the_more_legible_color() {
    let theme = Theme::new("#11141A", "#999999", "#F7F8FB", 8);
    assert_eq!(theme.on_accent, Color::rgb(0x22, 0x1B, 0x20));
    let theme = Theme::new("#11141A", "#202020", "#F7F8FB", 8);
    assert_eq!(theme.on_accent, Color::rgb(255, 255, 255));
    let theme = Theme::new("#11141A", "#FFFFFF00", "#F7F8FB", 8);
    assert_eq!(theme.on_accent, Color::rgb(255, 255, 255));
}

#[test]
fn raster_icons_reject_invalid_pixels_and_dimension_overflow() {
    assert_eq!(
        RasterIcon::new("icon".into(), 1, 1, vec![255, 0, 0, 128]),
        Err(RasterIconError::NotPremultiplied { pixel_index: 0 })
    );
    assert_eq!(
        RasterIcon::new("icon".into(), u32::MAX, 1, vec![]),
        Err(RasterIconError::DimensionsTooLarge)
    );
    let icon = RasterIcon::new("icon".into(), 1, 1, vec![128, 64, 0, 128])
        .expect("valid premultiplied pixels should load");
    assert_eq!(icon.stride(), 4);
    assert_eq!(icon.pixels(), [128, 64, 0, 128]);
}

#[test]
fn dpi_conversion_rounds_and_saturates_without_overflow() {
    assert_eq!(DpiScale::from_system(144).physical(3), 5);
    assert_eq!(DpiScale::from_system(0).physical(38), 38);
    assert_eq!(DpiScale::from_system(u32::MAX).physical(u32::MAX), u32::MAX);
}

#[test]
fn clean_surfaces_stay_idle_until_invalidated() {
    let mut surface = ScheduledSurface::new(0);
    FramePass::new(FrameTrigger::Changes)
        .render(&mut surface, |renders| {
            *renders += 1;
            Ok::<_, ()>(FrameOutcome::complete(false))
        })
        .expect("first frame should render");
    let mut pass = FramePass::new(FrameTrigger::AnimationTick);
    let result: Result<(), ()> = pass.render(&mut surface, |_| {
        panic!("clean idle surface should not render")
    });
    assert_eq!(result, Ok(()));
    assert_eq!(*surface.value(), 1);
    assert!(!pass.animation_active());
    surface.invalidate();
    FramePass::new(FrameTrigger::Changes)
        .render(&mut surface, |renders| {
            *renders += 1;
            Ok::<_, ()>(FrameOutcome::complete(false))
        })
        .expect("invalidated surface should render");
    assert_eq!(*surface.value(), 2);
}

#[test]
fn retry_and_failed_frames_remain_pending() {
    let mut surface = ScheduledSurface::new(());
    let mut pass = FramePass::new(FrameTrigger::Changes);
    pass.render(&mut surface, |()| Ok::<_, ()>(FrameOutcome::Retry))
        .expect("retry should schedule another frame");
    assert!(surface.is_dirty());
    assert!(pass.animation_active());
    let result = FramePass::new(FrameTrigger::AnimationTick)
        .render(&mut surface, |()| Err("device lost"));
    assert_eq!(result, Err("device lost"));
    assert!(surface.is_dirty());
}
