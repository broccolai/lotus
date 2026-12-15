//! Iced adapter for the framework's shared design tokens.

use iced::font::Weight;
use iced::widget::{self, container};
use iced::{Color, Element, Fill, Font, Pixels, Theme};
use lotus_framework_core::theme::metrics::PANEL_RADIUS;
pub(crate) use lotus_framework_core::theme::metrics::{GAP, INSET, WORKSPACE_RADIUS};
use lotus_framework_core::theme::{
    ATTENTION, BODY_FAMILY, MUTED, SUCCESS, WORKSPACE_SURFACE_OPACITY,
};
pub use lotus_framework_core::theme::{
    ActiveTheme, CustomTheme, Palette, Preferences, Preset, Rgb, TextRole, ThemeChoice,
    ThemeSelection, readable_accent,
};

pub(crate) const DISABLED_INK: f32 = 0.55;
pub(crate) const FIGURES: Font =
    Font::with_name(lotus_framework_core::typography::FIGURE_FAMILY);
pub const BODY_FONT: Font = Font::with_name(BODY_FAMILY);

pub(crate) const fn color(Rgb(red, green, blue): Rgb) -> Color {
    Color::from_rgb8(red, green, blue)
}

pub fn preset(preset: Preset) -> Theme {
    appearance(Preferences {
        preset,
        custom_accent: None,
    })
}

pub fn graphite_rose() -> Theme {
    preset(Preset::GraphiteRose)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum WindowMaterial {
    #[default]
    Opaque,
    /// Canvas opacity for a window with a native backdrop.
    Translucent(f32),
}

pub fn appearance(preferences: Preferences) -> Theme {
    window_appearance(preferences, WindowMaterial::Opaque)
}

/// Applies material to the canvas while keeping text and utility panels opaque.
pub fn window_appearance(preferences: Preferences, material: WindowMaterial) -> Theme {
    window_palette(preferences.preset.name(), preferences.palette(), material)
}

/// Apply a custom theme with the same material and fixed semantic colors.
pub fn custom_appearance(custom: CustomTheme, material: WindowMaterial) -> Theme {
    window_palette("Custom", custom.palette(), material)
}

/// Render the selected or previewed palette with the window's own material.
pub fn active_appearance(active: ActiveTheme, material: WindowMaterial) -> Theme {
    match active {
        ActiveTheme::Stock(preset) => window_appearance(
            Preferences {
                preset,
                custom_accent: None,
            },
            material,
        ),
        ActiveTheme::Custom(custom) => custom_appearance(custom, material),
    }
}

/// Reserve the selected accent for the surrounding glass. Controls use the
/// foreground for emphasis, leaving semantic status colours intact.
pub fn framed_appearance(active: ActiveTheme, material: WindowMaterial) -> Theme {
    let mut palette = active.palette();
    palette.accent = palette.foreground;
    let name = match active {
        ActiveTheme::Stock(preset) => preset.name(),
        ActiveTheme::Custom(_) => "Custom",
    };
    window_palette(name, palette, material)
}

fn window_palette(name: &'static str, palette: Palette, material: WindowMaterial) -> Theme {
    let alpha = match material {
        WindowMaterial::Translucent(opacity) if opacity.is_finite() => {
            opacity.clamp(0.0, 1.0)
        }
        WindowMaterial::Opaque | WindowMaterial::Translucent(_) => 1.0,
    };
    Theme::custom(
        name,
        iced::theme::Palette {
            background: Color {
                a: alpha,
                ..color(palette.background)
            },
            text: color(palette.foreground),
            primary: color(palette.accent),
            success: color(SUCCESS),
            danger: color(ATTENTION),
            warning: color(ATTENTION),
        },
    )
}

/// Opaque app chrome for a renderer that draws its own themed surface.
pub fn chrome(theme: &Theme) -> Color {
    let [red, green, blue, _] = theme.palette().background.into_rgba8();
    color(Rgb(red, green, blue).chrome())
}

pub(crate) fn text<'a>(role: TextRole, value: impl Into<String>) -> widget::Text<'a> {
    let (size, line_height) = role.metrics();
    let text = widget::text(value.into())
        .font(font(role))
        .size(size)
        .line_height(Pixels(line_height));
    if role == TextRole::Caption {
        text.color(MUTED_TEXT)
    } else {
        text
    }
}

pub(crate) const fn font(role: TextRole) -> Font {
    match role {
        TextRole::Wordmark => Font {
            weight: Weight::Bold,
            ..BODY_FONT
        },
        TextRole::Number => Font {
            weight: Weight::Semibold,
            ..FIGURES
        },
        TextRole::SummaryValue => FIGURES,
        TextRole::DisplayTitle | TextRole::ProfileName => Font {
            weight: Weight::Semibold,
            ..BODY_FONT
        },
        _ => BODY_FONT,
    }
}

/// Body text with the suite's font, metrics, and theme color.
pub fn body<'a>(value: impl Into<String>) -> widget::Text<'a> {
    text(TextRole::Body, value)
}

/// Body-sized quantities and prices, with equal digit advances and natural units.
pub fn quantity<'a>(value: impl Into<String>) -> widget::Text<'a> {
    body(value).font(FIGURES)
}

/// Secondary text with the suite's caption metrics and tint.
pub fn caption<'a>(value: impl Into<String>) -> widget::Text<'a> {
    text(TextRole::Caption, value)
}

pub(crate) fn heading<'a>(value: impl Into<String>) -> widget::Text<'a> {
    text(TextRole::Heading, value)
}

pub fn window<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container::Container::new(content)
        .width(Fill)
        .height(Fill)
        .style(window_surface)
        .into()
}

pub(crate) fn window_surface(theme: &Theme) -> container::Style {
    let palette = theme.palette();
    container::Style::default()
        .background(palette.background)
        .color(palette.text)
}

pub(crate) fn workspace_surface() -> container::Style {
    container::Style::default()
        .background(Color::WHITE.scale_alpha(WORKSPACE_SURFACE_OPACITY))
        .border(iced::Border::default().rounded(PANEL_RADIUS))
}

/// Custom drawing uses the same ink as built-in labels.
pub const TEXT: Color = color(lotus_framework_core::theme::TEXT);
pub const MUTED_TEXT: Color = color(MUTED);

/// Inset forms and tables share one fill, outline and clip radius.
pub(crate) fn inset_surface(theme: &Theme) -> container::Style {
    container::Style::default()
        .background(Color::BLACK.scale_alpha(0.14))
        .border(
            iced::Border::default()
                .rounded(WORKSPACE_RADIUS)
                .width(1)
                .color(theme.palette().text.scale_alpha(0.055)),
        )
}

pub(crate) fn reading_background(theme: &Theme) -> Color {
    let mut ground = theme.palette().background;
    ground.a = 1.0 - (1.0 - ground.a) * 0.40;
    ground
}

pub(crate) fn workspace_color(background: Rgb) -> Color {
    if background == Preset::Smoked.palette().background {
        Color::from_rgb8(27, 26, 27)
    } else {
        color(background)
    }
}

/// Only the Smoked workspace gets the neutral glass treatment. Floating
/// controls and custom colours retain their own palette and opacity.
pub(crate) fn workspace_glass(theme: &Theme) -> (Color, Option<Color>) {
    use iced::theme::Base as _;

    if theme.name() != Preset::Smoked.name() {
        return (reading_background(theme), None);
    }
    let mut base = workspace_color(Preset::Smoked.palette().background);
    // The default 52% setting yields a 78% reading pane. Solid stays solid.
    base.a = 1.0 - (1.0 - theme.palette().background.a) * (0.22 / 0.48);
    let shade = Color::from_rgb8(19, 18, 19).scale_alpha(1.0 / 3.0);
    (base, Some(shade))
}
