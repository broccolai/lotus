use lotus_core::settings::DockSettings;
use lotus_settings::appearance::SurfacePreset;
use lotus_settings::scene::{SettingsAssets, SettingsControl, SettingsPage, SettingsScene};
use lotus_ui::presentation::PresentationPrimitive;
use lotus_ui::theme::Color;

#[test]
fn surface_labels_remain_readable_with_a_dark_foreground() {
    assert_surface_label_contrast("#FFFFFF", "#1D2026");
}

#[test]
fn surface_labels_remain_readable_on_a_light_custom_surface() {
    assert_surface_label_contrast("#FFFFFF", "#F7F8FB");
}

#[test]
fn transparent_custom_surface_labels_use_the_composited_background() {
    assert_surface_label_contrast("#FFFFFF00", "#1D2026");
}

fn assert_surface_label_contrast(background: &str, foreground: &str) {
    let settings = DockSettings {
        background_color: background.into(),
        foreground_color: foreground.into(),
        ..DockSettings::default()
    };
    let mut scene = SettingsScene::new(96, settings, false).unwrap();
    let navigation = scene
        .layout()
        .bounds(SettingsControl::Navigate(SettingsPage::Appearance))
        .unwrap();
    scene.pointer_activate(navigation.left + 1, navigation.top + 1);
    let assets = SettingsAssets {
        lotus: (),
        search: (),
        dismiss: (),
    };
    let presentation = scene.presentation(&assets, false);
    for (label, surface) in SurfacePreset::ALL
        .into_iter()
        .map(|preset| (preset.name(), preset.color()))
        .chain(std::iter::once(("Custom", background)))
    {
        let surface = Color::from_hex(surface).unwrap();
        let background = scene.theme().canvas.blend(surface, surface.alpha);
        let label_color = presentation
            .primitives
            .iter()
            .find_map(|primitive| match primitive {
                PresentationPrimitive::Text { value, color, .. } if value == label => {
                    Some(*color)
                }
                _ => None,
            })
            .unwrap();
        let text = background.blend(label_color, label_color.alpha);
        assert!(
            background.contrast_ratio(text) >= 4.5,
            "{label} label contrast is {}",
            background.contrast_ratio(text)
        );
    }
}
