//! The selected preset and the custom colors retained when switching presets.

use super::{CustomTheme, Palette, Preset};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeChoice {
    Stock(Preset),
    Custom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[must_use]
pub struct ThemeSelection {
    choice: ThemeChoice,
    custom: Option<CustomTheme>,
}

impl Default for ThemeSelection {
    fn default() -> Self {
        Self::new(ThemeChoice::Stock(Preset::default()), None)
    }
}

impl ThemeSelection {
    /// Restore a choice and its saved colors. A missing Custom theme uses the default preset.
    pub const fn new(choice: ThemeChoice, custom: Option<CustomTheme>) -> Self {
        let choice = match (choice, custom) {
            (ThemeChoice::Custom, None) => ThemeChoice::Stock(Preset::GraphiteRose),
            _ => choice,
        };
        Self { choice, custom }
    }

    pub const fn choice(self) -> ThemeChoice {
        self.choice
    }

    pub const fn saved_custom(self) -> Option<CustomTheme> {
        self.custom
    }

    /// Switch themes and retain the saved custom colors.
    pub const fn select(self, choice: ThemeChoice) -> Self {
        if matches!(choice, ThemeChoice::Custom) && self.custom.is_none() {
            return self;
        }
        Self { choice, ..self }
    }

    pub const fn apply_custom(custom: CustomTheme) -> Self {
        Self::new(ThemeChoice::Custom, Some(custom))
    }

    /// The live preview takes precedence only while the editor is open.
    pub const fn resolve(self, preview: Option<CustomTheme>) -> ActiveTheme {
        if let Some(custom) = preview {
            return ActiveTheme::Custom(custom);
        }
        match (self.choice, self.custom) {
            (ThemeChoice::Stock(preset), _) => ActiveTheme::Stock(preset),
            (ThemeChoice::Custom, Some(custom)) => ActiveTheme::Custom(custom),
            (ThemeChoice::Custom, None) => ActiveTheme::Stock(Preset::GraphiteRose),
        }
    }

    pub const fn editor_seed(self) -> Palette {
        match self.custom {
            Some(custom) => custom.palette(),
            None => self.resolve(None).palette(),
        }
    }
}

/// The palette to render, including a transient preview if one is present.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActiveTheme {
    Stock(Preset),
    Custom(CustomTheme),
}

impl ActiveTheme {
    pub const fn palette(self) -> Palette {
        match self {
            Self::Stock(preset) => preset.palette(),
            Self::Custom(custom) => custom.palette(),
        }
    }
}
