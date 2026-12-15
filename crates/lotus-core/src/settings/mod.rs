mod codec;
mod compatibility;
mod model;
mod options;
mod store;

pub use codec::{SettingsDecodeError, decode_settings};
pub use model::{
    ApplicationIconOverride, CURRENT_APPEARANCE_VERSION, CURRENT_ONBOARDING_VERSION,
    CURRENT_SETTINGS_SCHEMA_VERSION, DockSettings, DockZone, InterfaceFont,
    NotificationBadgeStyle, PinnedApp, UpdateChannel, WindowPickerStyle,
    merge_application_icon_overrides,
};
pub use options::{
    GeneralOptions, SearchOptions, SetupOptions, StatusOptions, TaskbarOptions,
};
pub use store::{
    SettingsLoad, SettingsLoadSource, SettingsReset, SettingsStore, SettingsStoreError,
};
