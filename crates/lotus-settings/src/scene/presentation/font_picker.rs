use lotus_ui::presentation::{FontFamily, FontWeight, Presentation, TextStyle};

use super::super::font_picker::FontPickerState;
use super::super::{SettingsControl, SettingsLayout, SettingsScene};
use super::{fill, rect, settings_rect as sr, stroke, text};
pub(super) fn present_font_picker<Asset: Clone>(
    scene: &SettingsScene,
    output: &mut Presentation<Asset>,
    layout: &SettingsLayout,
) {
    let Some(picker) = scene.font_picker_state() else {
        return;
    };
    let theme = scene.theme();
    output.push(fill(
        rect(0, 0, layout.size.width(), layout.size.height()),
        0.0,
        theme.canvas.with_alpha(0.72),
    ));
    let card = FontPickerState::card(scene);
    output.push(fill(
        sr(card),
        super::scaled(scene, 18.0),
        theme.elevated_surface,
    ));
    output.push(stroke(
        sr(card),
        super::scaled(scene, 18.0),
        1.0,
        theme.border_strong,
    ));
    output.push(text(
        "Interface font",
        rect(
            card.left + scene.scale(24),
            card.top + scene.scale(18),
            card.width - scene.scale(72),
            scene.scale(36),
        ),
        style(scene, 18.0, FontWeight::Semibold, false),
        theme.text,
    ));
    present_controls(scene, output, picker);
    if let Some((_, thumb)) = picker.scrollbar(scene) {
        output.push(fill(
            rect(
                thumb.left + scene.scale(4),
                thumb.top,
                scene.scale(4),
                thumb.height,
            ),
            super::scaled(scene, 2.0),
            theme.text_muted.with_alpha(0.45),
        ));
    }
    if picker.filtered().is_empty() {
        output.push(text(
            "No installed fonts match",
            rect(
                card.left + scene.scale(24),
                card.top + scene.scale(190),
                card.width - scene.scale(48),
                scene.scale(40),
            ),
            style(scene, 14.0, FontWeight::Normal, true),
            theme.text_muted,
        ));
    }
}

fn present_controls<Asset>(
    scene: &SettingsScene,
    output: &mut Presentation<Asset>,
    picker: &FontPickerState,
) {
    let theme = scene.theme();
    for (control, bounds) in picker.controls(scene) {
        if scene.focus_visible
            && scene.focused == Some(control)
            && !matches!(control, SettingsControl::FontRow(_))
        {
            output.push(stroke(
                sr(bounds),
                super::scaled(scene, 6.0),
                1.0,
                theme.accent,
            ));
        }
        match control {
            SettingsControl::CloseFontPicker => output.push(text(
                "×",
                sr(bounds),
                style(scene, 18.0, FontWeight::Normal, true),
                theme.text_muted,
            )),
            SettingsControl::FontSearch => {
                output.push(fill(sr(bounds), super::scaled(scene, 6.0), theme.control));
                let query = picker.query();
                output.push(text(
                    if query.is_empty() {
                        "Search installed fonts"
                    } else {
                        query
                    },
                    sr(super::inset_all(bounds, scene.scale(12))),
                    style(scene, 14.0, FontWeight::Normal, false),
                    if query.is_empty() {
                        theme.text_muted
                    } else {
                        theme.text
                    },
                ));
            }
            SettingsControl::FontRow(index) => {
                if let Some(font) = picker.fonts().get(index) {
                    let selected = lotus_core::settings::InterfaceFont::system(font)
                        == scene.draft().interface_font;
                    let hovered = scene.hovered == Some(control);
                    if selected || hovered {
                        output.push(fill(
                            sr(bounds),
                            super::scaled(scene, 6.0),
                            if selected {
                                theme.accent.with_alpha(0.14)
                            } else {
                                theme.control_hover
                            },
                        ));
                    }
                    if scene.focus_visible && scene.focused == Some(control) {
                        output.push(stroke(
                            sr(bounds),
                            super::scaled(scene, 6.0),
                            1.0,
                            theme.accent,
                        ));
                    }
                    output.push(text(
                        font,
                        rect(
                            bounds.left + scene.scale(12),
                            bounds.top,
                            bounds.width.saturating_sub(scene.scale(if index < 2 {
                                124
                            } else {
                                24
                            })),
                            bounds.height,
                        ),
                        style(scene, 14.0, FontWeight::Normal, false),
                        theme.text,
                    ));
                    if index < 2 {
                        output.push(text(
                            "Recommended",
                            rect(
                                bounds.left + bounds.width - scene.scale(112),
                                bounds.top,
                                scene.scale(100),
                                bounds.height,
                            ),
                            style(scene, 12.0, FontWeight::Normal, true),
                            theme.accent,
                        ));
                    }
                }
            }
            _ => {}
        }
    }
}

fn style(
    scene: &SettingsScene,
    size: f32,
    weight: FontWeight,
    centered: bool,
) -> TextStyle {
    super::style(
        super::scaled(scene, size),
        FontFamily::DefaultInterface,
        weight,
        centered,
    )
}
