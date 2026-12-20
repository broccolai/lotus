mod changes;
mod codec;
mod compatibility;
mod model;
mod modules;
mod options;
mod store;

pub use changes::SettingsChanges;
pub use codec::{SettingsDecodeError, decode_settings};
pub use model::{
    ApplicationIconOverride, CURRENT_APPEARANCE_VERSION, CURRENT_ONBOARDING_VERSION,
    CURRENT_SETTINGS_SCHEMA_VERSION, DockSettings, DockZone, InterfaceFont, PinnedApp,
    UpdateChannel, WindowPickerStyle, merge_application_icon_overrides,
};
pub use modules::ModuleSet;
pub use options::{
    GeneralOptions, SearchOptions, SetupOptions, StatusOptions, TaskbarOptions,
};
pub use store::{
    PreparedSettings, SettingsLoad, SettingsLoadSource, SettingsReset, SettingsStore,
    SettingsStoreError,
};

pub fn bundled_defaults() -> Result<DockSettings, SettingsDecodeError> {
    decode_settings(include_str!("../../assets/settings.default.json"))
}
