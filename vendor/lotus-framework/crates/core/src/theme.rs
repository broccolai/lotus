//! Colors, typography and geometry shared across renderers.

mod selection;

use std::fmt;

pub use selection::{ActiveTheme, ThemeChoice, ThemeSelection};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const fn from_hex(value: u32) -> Self {
        let [_, red, green, blue] = value.to_be_bytes();
        Self(red, green, blue)
    }

    /// Utility chrome is slightly lighter than the surrounding neutral surface.
    #[must_use]
    pub const fn chrome(self) -> Self {
        let Self(red, green, blue) = self;
        Self(
            red.saturating_add(11),
            green.saturating_add(11),
            blue.saturating_add(11),
        )
    }

    fn luminance_over(self, overlay: Self, opacity: f32) -> f32 {
        self.luminance_layers(0.0, overlay, opacity)
    }

    fn luminance_layers(self, white_opacity: f32, overlay: Self, opacity: f32) -> f32 {
        let linear = |base: u8, overlay: u8| {
            let base = f32::from(base) * (1.0 - white_opacity) + 255.0 * white_opacity;
            let value = (base * (1.0 - opacity) + f32::from(overlay) * opacity) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };

        let Self(red, green, blue) = self;
        0.2126 * linear(red, overlay.0)
            + 0.7152 * linear(green, overlay.1)
            + 0.0722 * linear(blue, overlay.2)
    }
}

pub const BLOSSOM: Rgb = Rgb::from_hex(0x00f5_a5a5);
pub const TEXT: Rgb = Rgb::from_hex(0x00f1_ecec);
pub const MUTED: Rgb = Rgb::from_hex(0x00b5_abad);
pub const SUCCESS: Rgb = Rgb::from_hex(0x00a8_c3a3);
pub const ATTENTION: Rgb = Rgb::from_hex(0x00e6_bd82);
pub const CONTROL_PRESS_OPACITY: f32 = 0.045;
pub const ROW_SELECTION_OPACITY: f32 = 0.09;
pub const ACCENT_CONTROL_PRESS_OPACITY: f32 = 0.13;
pub const CONTROL_HOVER_OPACITY: f32 = 0.08;
pub const ACCENT_CONTROL_OPACITY: f32 = 0.14;
pub const ACCENT_CONTROL_HOVER_OPACITY: f32 = 0.17;
pub const WORKSPACE_SURFACE_OPACITY: f32 = 0.075;

const WHITE: Rgb = Rgb(u8::MAX, u8::MAX, u8::MAX);
const BLACK: Rgb = Rgb(0, 0, 0);
const TEXT_CONTRAST: f32 = 4.6;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Palette {
    pub background: Rgb,
    pub foreground: Rgb,
    pub accent: Rgb,
}

/// Validated background and accent for a dark desktop theme.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CustomTheme(Palette);

impl CustomTheme {
    pub fn new(mut background: Rgb, accent: Rgb) -> Self {
        while background != BLACK && !readable_background(background) {
            let Rgb(red, green, blue) = background;
            let shade = |channel: u8| channel - channel.div_ceil(10);
            background = Rgb(shade(red), shade(green), shade(blue));
        }
        let accent = lift_accent(accent, |accent| brightest_control(background, accent));
        Self(Palette {
            background,
            foreground: TEXT,
            accent,
        })
    }

    pub const fn palette(self) -> Palette {
        self.0
    }
}

fn readable_background(background: Rgb) -> bool {
    let surface = background
        .chrome()
        .luminance_over(WHITE, 0.0)
        .max(background.luminance_over(WHITE, WORKSPACE_SURFACE_OPACITY));
    contrast(TEXT, brightest_control(background, WHITE)) >= TEXT_CONTRAST
        && [MUTED, SUCCESS, ATTENTION]
            .into_iter()
            .all(|color| contrast(color, surface) >= TEXT_CONTRAST)
}

fn brightest_control(background: Rgb, accent: Rgb) -> f32 {
    let chrome = background.chrome();
    chrome
        .luminance_over(WHITE, CONTROL_HOVER_OPACITY)
        .max(chrome.luminance_over(accent, ACCENT_CONTROL_HOVER_OPACITY))
        .max(background.luminance_layers(
            WORKSPACE_SURFACE_OPACITY,
            WHITE,
            CONTROL_HOVER_OPACITY,
        ))
        .max(background.luminance_layers(
            WORKSPACE_SURFACE_OPACITY,
            accent,
            ACCENT_CONTROL_HOVER_OPACITY,
        ))
}

fn contrast(foreground: Rgb, background: f32) -> f32 {
    (foreground.luminance_over(WHITE, 0.0) + 0.05) / (background + 0.05)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Preferences {
    pub preset: Preset,
    pub custom_accent: Option<Rgb>,
}

impl Preferences {
    pub fn palette(self) -> Palette {
        let mut palette = self.preset.palette();
        palette.accent = readable_accent(self.custom_accent.unwrap_or(palette.accent));
        palette
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Preset {
    #[default]
    GraphiteRose,
    Slate,
    Charcoal,
    Lotus,
    Graphite,
    Midnight,
    Smoked,
}

impl Preset {
    pub const ALL: [Self; 7] = [
        Self::GraphiteRose,
        Self::Slate,
        Self::Charcoal,
        Self::Lotus,
        Self::Graphite,
        Self::Midnight,
        Self::Smoked,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::GraphiteRose => "Graphite Rose",
            Self::Slate => "Slate",
            Self::Charcoal => "Charcoal",
            Self::Lotus => "Lotus",
            Self::Graphite => "Graphite",
            Self::Midnight => "Midnight",
            Self::Smoked => "Smoked",
        }
    }

    pub const fn palette(self) -> Palette {
        let (background, accent) = match self {
            Self::GraphiteRose => (0x001a_222d, BLOSSOM),
            Self::Slate => (0x0020_262e, Rgb::from_hex(0x00a2_bfe4)),
            Self::Charcoal => (0x0024_2424, Rgb::from_hex(0x00c5_b5e5)),
            Self::Lotus => (0x0011_141a, BLOSSOM),
            Self::Graphite => (0x0019_191b, BLOSSOM),
            Self::Midnight => (0x000d_1524, BLOSSOM),
            Self::Smoked => (0x0022_2126, BLOSSOM),
        };
        Palette {
            background: Rgb::from_hex(background),
            foreground: TEXT,
            accent,
        }
    }
}

impl fmt::Display for Preset {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// Resolves accent text for the brightest utility, selection and hover surfaces.
pub fn readable_accent(accent: Rgb) -> Rgb {
    lift_accent(accent, |accent| {
        Preset::ALL
            .into_iter()
            .map(|preset| {
                let chrome = preset.palette().background.chrome();
                chrome
                    .luminance_over(WHITE, CONTROL_HOVER_OPACITY)
                    .max(chrome.luminance_over(accent, ACCENT_CONTROL_HOVER_OPACITY))
            })
            .fold(0.0, f32::max)
    })
}

fn lift_accent(mut accent: Rgb, surface: impl Fn(Rgb) -> f32) -> Rgb {
    while accent != WHITE && contrast(accent, surface(accent)) < TEXT_CONTRAST {
        let Rgb(red, green, blue) = accent;
        let lift = |value: u8| value + (u8::MAX - value).div_ceil(10);
        accent = Rgb(lift(red), lift(green), lift(blue));
    }
    accent
}

pub mod metrics {
    pub const UNIT: f32 = 4.0;
    pub const GAP: f32 = 2.0 * UNIT;
    pub const SECTION_GAP: f32 = 3.0 * UNIT;
    pub const INSET: f32 = 4.0 * UNIT;
    pub const COMPACT_CONTROL: f32 = 28.0;
    pub const CONTROL: f32 = 32.0;
    pub const LARGE_CONTROL: f32 = 44.0;
    pub const ROW_ACTION_WIDTH: f32 = 88.0;
    pub const FOOTER_ACTION_WIDTH: f32 = 92.0;
    pub const DIALOG_ACTION_WIDTH: f32 = 152.0;
    pub const RAIL_WIDTH: f32 = 56.0;
    pub const RAIL_TARGET: f32 = 40.0;
    pub const WORKSPACE_FRAME_INSET: f32 = GAP;
    pub const WORKSPACE_SIDEBAR_WIDTH: f32 = 336.0;
    pub const WINDOW_ACTIONS_WIDTH: f32 =
        2.0 * LARGE_CONTROL + UNIT + 2.0 * SECTION_GAP + WORKSPACE_FRAME_INSET;
    pub const WINDOW_CHROME_HEIGHT: f32 = LARGE_CONTROL;
    pub const ROW: f32 = 44.0;
    pub const PROGRESS_ROW_HEIGHT: f32 = 48.0;
    pub const EVENT_ROW_HEIGHT: f32 = 56.0;
    pub const EVENT_ICON_SIZE: f32 = 32.0;
    // Adjacent buttons, fields and segmented tracks share one silhouette.
    pub const CONTROL_RADIUS: f32 = 6.0;
    pub const SMALL_RADIUS: f32 = 4.0;
    pub const PANEL_RADIUS: f32 = 8.0;
    // The workspace should never look rounder than the native window around it.
    pub const WORKSPACE_RADIUS: f32 = PANEL_RADIUS;

    /// For closely nested edges with equal horizontal and vertical insets.
    /// Independent surfaces keep their own radius even across a wide gutter.
    pub const fn inset_radius(outer: f32, inset: f32) -> f32 {
        (outer - inset).max(0.0)
    }
}

pub use crate::typography::{FAMILY as BODY_FAMILY, FAMILY as WORDMARK_FAMILY};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextRole {
    Body,
    Caption,
    Heading,
    DisplayTitle,
    ProfileName,
    Number,
    SummaryValue,
    Wordmark,
}

impl TextRole {
    /// Font size and line height, in DIPs.
    pub const fn metrics(self) -> (f32, f32) {
        match self {
            Self::Body => (13.0, 18.0),
            Self::Caption => (12.0, 16.0),
            Self::Heading => (20.0, 26.0),
            Self::DisplayTitle | Self::Wordmark => (28.0, 32.0),
            Self::ProfileName => (36.0, 44.0),
            Self::Number => (16.0, 20.0),
            Self::SummaryValue => (20.0, 24.0),
        }
    }
}
