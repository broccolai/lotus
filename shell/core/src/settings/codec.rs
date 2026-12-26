use thiserror::Error;

use super::compatibility::decode_compatible_value;
use super::model::{
    CURRENT_APPEARANCE_VERSION, CURRENT_ONBOARDING_VERSION,
    CURRENT_SETTINGS_SCHEMA_VERSION, DEFAULT_BACKGROUND_OPACITY, DockSettings,
};

#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("invalid Lotus settings: {0}")]
pub struct SettingsDecodeError(pub(super) String);

impl From<std::str::Utf8Error> for SettingsDecodeError {
    fn from(error: std::str::Utf8Error) -> Self {
        Self(error.to_string())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct DecodedSettings {
    pub settings: DockSettings,
    pub source_schema_version: u32,
    pub has_appearance_version: bool,
    pub has_onboarding_version: bool,
}

impl From<serde_json::Error> for SettingsDecodeError {
    fn from(error: serde_json::Error) -> Self {
        Self(error.to_string())
    }
}

pub fn decode_settings(source: &str) -> Result<DockSettings, SettingsDecodeError> {
    Ok(decode_settings_document(source)?.settings)
}

pub(super) fn decode_settings_document(
    source: &str,
) -> Result<DecodedSettings, SettingsDecodeError> {
    let value = decode_compatible_value(source)?;

    let object = value
        .as_object()
        .ok_or_else(|| SettingsDecodeError("settings root must be a JSON object".into()))?;
    let source_schema_version = object.get("schemaVersion").map_or(Ok(0), |value| {
        serde_json::from_value::<u32>(value.clone()).map_err(SettingsDecodeError::from)
    })?;
    let has_appearance_version = object.contains_key("appearanceVersion");
    let has_onboarding_version = object.contains_key("onboardingVersion");

    Ok(DecodedSettings {
        settings: serde_json::from_value::<DockSettings>(value)?.normalized(),
        source_schema_version,
        has_appearance_version,
        has_onboarding_version,
    })
}

pub(super) fn apply_settings_migrations(decoded: &mut DecodedSettings) -> bool {
    if decoded.source_schema_version != 0 {
        return false;
    }

    let settings = &mut decoded.settings;
    let needs_onboarding_migration = !decoded.has_onboarding_version;
    let needs_appearance_migration =
        !decoded.has_appearance_version || settings.appearance_version < 2;
    let needs_frosted_material_migration = !decoded.has_appearance_version
        || settings.appearance_version < CURRENT_APPEARANCE_VERSION;

    if needs_onboarding_migration {
        settings.onboarding_version = CURRENT_ONBOARDING_VERSION;
    }
    if needs_appearance_migration {
        settings.corner_radius = 8;
        settings.icon_size = 38;
        settings.item_spacing = 8;
        settings.horizontal_padding = 12;
        settings.vertical_padding = 8;
    }
    if needs_frosted_material_migration {
        settings.background_opacity =
            settings.background_opacity.max(DEFAULT_BACKGROUND_OPACITY);
        settings.appearance_version = CURRENT_APPEARANCE_VERSION;
    }

    settings.schema_version = CURRENT_SETTINGS_SCHEMA_VERSION;

    true
}
