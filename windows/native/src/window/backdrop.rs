use std::ffi::c_void;
use std::mem::{size_of, size_of_val};

use lotus_core::settings::DockSettings;
use lotus_window_material::apply_accent;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DWMSBT_NONE, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DWMWCP_ROUNDSMALL, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::UI::Controls::MARGINS;

use crate::WindowHandle;

pub fn apply_dock_settings(window: WindowHandle, settings: &DockSettings) {
    apply_material(window.raw(), DWMWCP_ROUNDSMALL, settings);
}

pub fn apply_context_menu_settings(window: WindowHandle, settings: &DockSettings) -> bool {
    apply_material(window.raw(), DWMWCP_ROUNDSMALL, settings)
}

pub fn apply_popup_settings(window: WindowHandle, settings: &DockSettings) {
    apply_material(window.raw(), DWMWCP_ROUND, settings);
}

fn apply_material(
    hwnd: HWND,
    corner: windows::Win32::Graphics::Dwm::DWM_WINDOW_CORNER_PREFERENCE,
    settings: &DockSettings,
) -> bool {
    let tint = settings.use_acrylic.then(|| acrylic_tint(settings));
    initialize_frame(hwnd, corner);
    // SAFETY: Lotus owns this live window for the entire settings callback.
    let applied = unsafe { apply_accent(hwnd, tint) };
    if !applied {
        crate::diagnostics::record_message("desktop.backdrop", "Window accent rejected");
    }
    applied
}

pub fn initialize_popup(window: WindowHandle) {
    initialize_frame(window.raw(), DWMWCP_ROUND);
}

fn initialize_frame(
    hwnd: HWND,
    corner: windows::Win32::Graphics::Dwm::DWM_WINDOW_CORNER_PREFERENCE,
) {
    // Match Petal and Settings. The explicit accent owns the blur on every host.
    let backdrop = DWMSBT_NONE;
    let border_color = DWMWA_COLOR_NONE;
    let dark_mode = 1_i32;
    let margins = MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };

    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark_mode).cast::<c_void>(),
            size_u32::<i32>(),
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner).cast::<c_void>(),
            value_size_u32(&corner),
        );
        if let Err(error) = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&raw const backdrop).cast::<c_void>(),
            value_size_u32(&backdrop),
        ) {
            crate::diagnostics::record_error("desktop.backdrop", &error);
        }
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&raw const border_color).cast::<c_void>(),
            value_size_u32(&border_color),
        );
        let _ = DwmExtendFrameIntoClientArea(hwnd, &raw const margins);
    }
}

fn acrylic_tint(settings: &DockSettings) -> u32 {
    let color = settings.background_color.trim_start_matches('#');
    let rgb = u32::from_str_radix(&color[..color.len().min(6)], 16).unwrap_or(0x11_14_1A);
    let red = (rgb >> 16) & 0xFF;
    let green = (rgb >> 8) & 0xFF;
    let blue = rgb & 0xFF;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "normalized opacity is finite and clamped to 0.08..=0.95"
    )]
    let alpha = (settings.background_opacity * 255.0).round() as u32;
    (alpha << 24) | (blue << 16) | (green << 8) | red
}

pub(crate) fn preview_tint(settings: &DockSettings) -> Option<u32> {
    // Windows can accept an accent but substitute a fully opaque background.
    // A snap target must leave the windows underneath visible.
    (settings.use_acrylic && crate::desktop::host::SessionProbe::transparency_enabled())
        .then(|| acrylic_tint(settings))
}

pub(crate) fn apply_preview_acrylic(window: WindowHandle, radius: u32, tint: u32) {
    // SAFETY: The preview owns this window until the gesture ends. Its
    // translucent fill and outline stand on their own if DWM declines.
    if unsafe { apply_accent(window.raw(), Some(tint)) } {
        super::procedure::apply_rounded_region(window.raw(), radius);
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "Win32 structure sizes are fixed and far below u32::MAX"
)]
const fn size_u32<T>() -> u32 {
    size_of::<T>() as u32
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "Win32 attribute values are fixed-size ABI types far below u32::MAX"
)]
fn value_size_u32<T>(value: &T) -> u32 {
    size_of_val(value) as u32
}
