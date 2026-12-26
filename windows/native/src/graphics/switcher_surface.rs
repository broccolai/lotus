pub use super::surface::CompositionSurfaceState as SwitcherCompositionSurfaceState;
use crate::window::SwitcherWindow;

/// Acrylic belongs to the HWND. Clearing only the swap chain still flashes
/// a panel when the switcher takes focus for a quick Alt+Tab.
pub fn clear_switcher_accent(window: &SwitcherWindow) {
    // SAFETY: The borrowed switcher owns the live HWND throughout the call.
    if !unsafe { lotus_window_material::apply_accent(window.handle().raw(), None) } {
        crate::diagnostics::record_message(
            "desktop.backdrop",
            "Switcher accent clear rejected",
        );
    }
}
