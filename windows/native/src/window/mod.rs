mod auto_hide;
pub mod backdrop;
mod context_menu;
pub(crate) mod display;
mod dock;
pub mod dpi;
pub mod dwm_thumbnail;
mod events;
pub mod interaction;
pub(crate) mod messages;
pub(crate) mod native;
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
