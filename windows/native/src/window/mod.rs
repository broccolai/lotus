mod auto_hide;
pub mod backdrop;

/// Read the user's animation choice at transition boundaries.
pub fn reduced_motion() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
        SystemParametersInfoW,
    };
    let mut enabled = windows::core::BOOL::default();
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL and retains no pointer.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_err()
        || !enabled.as_bool()
}
mod context_menu;
pub(crate) mod display;
mod dock;
pub mod dpi;
pub mod dwm_thumbnail;
mod events;
pub mod interaction;
pub(crate) mod messages;
pub(crate) mod native;
pub mod peek;
pub mod photo;
mod procedure;
mod search;
mod status;
mod switcher;
mod transient;

pub use auto_hide::{DockPointer, DockSurface};
pub use context_menu::{ContextMenuWindow, PopupAlignment};
pub use dock::DockWindow;
pub use events::{
    ContextMenuEvent, CursorMove, DismissReason, DismissRequest, DockContextRequest,
    DockEvent, PointerEvent, SearchEdit, SearchEvent, SelectionDirection, SignedPoint,
    StatusEvent, SwitcherEvent,
};
pub use lotus_dock::appbar::AppBarLayout;
pub use procedure::InteractionEvents;
pub(crate) use procedure::update_search_ime;
pub use search::{SearchPlacement, SearchWindow};
pub use status::{DockReplicaWindow, StatusWindow};
pub use switcher::{SwitcherPlacement, SwitcherWindow};
