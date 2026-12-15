//! Save a committed theme independently of the app's renderer and editor.

use std::io;
use std::path::Path;

use lotus_framework_core::theme::{CustomTheme, Preset, Rgb, ThemeChoice, ThemeSelection};
use serde::{Deserialize, Serialize};

use crate::{JsonFile, JsonFormat, WriteMode};

const VERSION: u8 = 1;
const MAX_BYTES: u64 = 4096;

/// Load the saved preset and retained Custom palette from a caller-owned file.
///
/// # Errors
/// Returns an error for invalid records, unsupported versions or failed reads.
pub fn load(path: &Path) -> io::Result<Option<ThemeSelection>> {
    let Some(record) = JsonFile::new(path).with_limit(MAX_BYTES).read::<Record>()? else {
        return Ok(None);
    };
    if record.version != VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported theme file version",
        ));
    }
    Ok(Some(ThemeSelection::new(
        record.choice.into(),
        record.custom.map(|custom| {
            let [r, g, b] = custom.background;
            let [ar, ag, ab] = custom.accent;
            CustomTheme::new(Rgb(r, g, b), Rgb(ar, ag, ab))
        }),
    )))
}

/// Atomically save the committed selection and any retained Custom palette.
///
/// # Errors
/// Returns an error if the file cannot be encoded or written.
pub fn save(path: &Path, selection: ThemeSelection) -> io::Result<()> {
    let record = Record {
        version: VERSION,
        choice: selection.choice().into(),
        custom: selection.saved_custom().map(|custom| {
            let palette = custom.palette();
            let Rgb(r, g, b) = palette.background;
            let Rgb(ar, ag, ab) = palette.accent;
            Colors {
                background: [r, g, b],
                accent: [ar, ag, ab],
            }
        }),
    };
    JsonFile::new(path).with_limit(MAX_BYTES).write(
        &record,
        JsonFormat::PrettyLine,
        WriteMode::Replace,
    )?;
    Ok(())
}

#[derive(Deserialize, Serialize)]
struct Record {
    version: u8,
    choice: Choice,
    custom: Option<Colors>,
}

#[derive(Deserialize, Serialize)]
struct Colors {
    background: [u8; 3],
    accent: [u8; 3],
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Choice {
    GraphiteRose,
    Slate,
    Charcoal,
    Lotus,
    Graphite,
    Midnight,
    Smoked,
    Custom,
}

impl From<Choice> for ThemeChoice {
    fn from(choice: Choice) -> Self {
        Self::Stock(match choice {
            Choice::GraphiteRose => Preset::GraphiteRose,
            Choice::Slate => Preset::Slate,
            Choice::Charcoal => Preset::Charcoal,
            Choice::Lotus => Preset::Lotus,
            Choice::Graphite => Preset::Graphite,
            Choice::Midnight => Preset::Midnight,
            Choice::Smoked => Preset::Smoked,
            Choice::Custom => return Self::Custom,
        })
    }
}

impl From<ThemeChoice> for Choice {
    fn from(choice: ThemeChoice) -> Self {
        match choice {
            ThemeChoice::Stock(Preset::GraphiteRose) => Self::GraphiteRose,
            ThemeChoice::Stock(Preset::Slate) => Self::Slate,
            ThemeChoice::Stock(Preset::Charcoal) => Self::Charcoal,
            ThemeChoice::Stock(Preset::Lotus) => Self::Lotus,
            ThemeChoice::Stock(Preset::Graphite) => Self::Graphite,
            ThemeChoice::Stock(Preset::Midnight) => Self::Midnight,
            ThemeChoice::Stock(Preset::Smoked) => Self::Smoked,
            ThemeChoice::Custom => Self::Custom,
        }
    }
}
