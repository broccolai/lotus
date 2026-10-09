use lotus_search::controller::SearchMode;
use lotus_search::scene::{LauncherResult, LauncherScene};
use lotus_ui::icon::Icon;
use lotus_ui::presentation::{Presentation, PresentationPrimitive};

fn presentation(dpi: u32, mode: SearchMode, empty: bool) -> Presentation<u8> {
    let results = if empty {
        Vec::new()
    } else {
        vec![
            LauncherResult::new("Initial"),
            LauncherResult::with_icon("Application", Icon::Embedded(1)),
            LauncherResult::command("Settings", Icon::Embedded(2)),
            LauncherResult::calculator("42", Icon::Embedded(3)),
        ]
    };
    LauncherScene::new(dpi, "> settings", mode, results, Some(0))
        .unwrap()
        .render_presentation(0)
}

fn assert_scaled(actual: f32, original: f32, scale: f32) {
    assert!((actual - original * scale).abs() < 0.0001);
}

fn assert_details_scale(original: &Presentation<u8>, scaled: &Presentation<u8>, dpi: u16) {
    let scale = f32::from(dpi) / 96.0;
    assert_eq!(original.primitives.len(), scaled.primitives.len());
    for (original, scaled) in original.primitives.iter().zip(&scaled.primitives) {
        match (original, scaled) {
            (
                PresentationPrimitive::Text { style: a, .. },
                PresentationPrimitive::Text { style: b, .. },
            ) => assert_scaled(b.size, a.size, scale),
            (
                PresentationPrimitive::TextCaret {
                    style: a,
                    top_inset: top_a,
                    bottom_inset: bottom_a,
                    width: width_a,
                    ..
                },
                PresentationPrimitive::TextCaret {
                    style: b,
                    top_inset: top_b,
                    bottom_inset: bottom_b,
                    width: width_b,
                    ..
                },
            ) => {
                assert_scaled(b.size, a.size, scale);
                assert_scaled(*top_b, *top_a, scale);
                assert_scaled(*bottom_b, *bottom_a, scale);
                assert_scaled(*width_b, *width_a, scale);
            }
            (
                PresentationPrimitive::FillRoundedRect { radius: a, .. },
                PresentationPrimitive::FillRoundedRect { radius: b, .. },
            ) => assert_scaled(*b, *a, scale),
            (
                PresentationPrimitive::StrokeRoundedRect {
                    radius: a,
                    width: wa,
                    ..
                },
                PresentationPrimitive::StrokeRoundedRect {
                    radius: b,
                    width: wb,
                    ..
                },
            ) => {
                assert_scaled(*b, *a, scale);
                assert_scaled(*wb, *wa, scale);
            }
            (PresentationPrimitive::Icon { .. }, PresentationPrimitive::Icon { .. }) => {}
            _ => panic!("presentation changed primitive kinds with DPI"),
        }
    }
}

#[test]
fn launcher_text_caret_and_chrome_scale_with_the_layout() {
    for mode in [
        SearchMode::Applications,
        SearchMode::Commands,
        SearchMode::Calculator,
    ] {
        let original = presentation(96, mode, false);
        for dpi in [120, 144, 192] {
            assert_details_scale(
                &original,
                &presentation(u32::from(dpi), mode, false),
                dpi,
            );
        }
    }
}

#[test]
fn empty_state_and_footer_text_scale_with_the_layout() {
    let mode = SearchMode::Applications;
    assert_details_scale(
        &presentation(96, mode, true),
        &presentation(192, mode, true),
        192,
    );
}
