use windows::Win32::UI::WindowsAndMessaging::WM_APP;

pub(crate) const SEARCH_CATALOG_WAKE: u32 = WM_APP + 0x4C6;
pub(crate) const MEDIA_WAKE: u32 = WM_APP + 0x4C9;
pub(crate) const UPDATE_WAKE: u32 = WM_APP + 0x4CA;
pub(crate) const OUTSIDE_CLICK: u32 = WM_APP + 0x4CD;
pub(crate) const WINDOW_TRACKER_REFRESH: u32 = WM_APP + 0x4CE;
pub(crate) const INPUT_WAKE: u32 = WM_APP + 0x4CF;
pub(crate) const ALT_TAB_FALLBACK_REPLAY: u32 = WM_APP + 0x4D0;
pub(crate) const ICON_HYDRATION_WAKE: u32 = WM_APP + 0x4D1;
pub(crate) const GRAPHICS_RECOVERY_WAKE: u32 = WM_APP + 0x4D3;
pub(crate) const INPUT_RESYNC: u32 = WM_APP + 0x4D4;
pub(crate) const RUNTIME_CONTINUATION: u32 = WM_APP + 0x4D5;
pub(crate) const DESKTOP_SHORTCUT: u32 = WM_APP + 0x4D7;
pub(crate) const SETTINGS_PERSISTENCE_WAKE: u32 = WM_APP + 0x4D6;
pub(crate) const DISPLAY_REFRESH: u32 = WM_APP + 0x4D8;
