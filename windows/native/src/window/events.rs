pub use lotus_core::input::{
    CursorMove, QueryEdit as SearchEdit, SelectionMove as SelectionDirection,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DockEvent {
    Wheel { x: i32, y: i32, delta: i32 },
    Resized { width: u32, height: u32 },
    DpiChanged { dpi: u32 },
    Pointer(PointerEvent),
    ContextMenuRequested(DockContextRequest),
    AnimationFrame,
    MascotAnimationDeadline,
    StatusRefreshRequested,
    RenderRequested,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatusEvent {
    Resized { width: u32, height: u32 },
    DpiChanged { dpi: u32 },
    Pointer(PointerEvent),
    RenderRequested,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DockContextRequest {
    Pointer {
        screen: SignedPoint,
        client: SignedPoint,
        shift_held: bool,
    },
    Keyboard {
        shift_held: bool,
    },
}

impl DockContextRequest {
    pub const fn shift_held(self) -> bool {
        match self {
            Self::Pointer { shift_held, .. } | Self::Keyboard { shift_held } => shift_held,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SignedPoint {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerEvent {
    Moved { x: i32, y: i32 },
    Left,
    LeftButtonPressed { x: i32, y: i32 },
    LeftButtonReleased { x: i32, y: i32, shift_held: bool },
    Cancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SearchEvent {
    TextInput(char),
    Edit(SearchEdit),
    PasteRequested,
    MoveSelection(SelectionDirection),
    Pointer(PointerEvent),
    ContextMenuRequested(DockContextRequest),
    DismissRequested(DismissRequest),
    SubmitRequested,
    Resized { width: u32, height: u32 },
    DpiChanged { dpi: u32 },
    ClockRefreshRequested,
    FocusRefreshRequested,
    RenderRequested,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContextMenuEvent {
    ContextRequested(DockContextRequest),
    PointerPressed {
        x: i32,
        y: i32,
        secondary: bool,
    },
    PointerMoved {
        x: i32,
        y: i32,
    },
    PointerLeft,
    PointerReleased {
        x: i32,
        y: i32,
        screen: Option<SignedPoint>,
    },
    MoveSelection(SelectionDirection),
    Scroll(SelectionDirection),
    SelectionRequested,
    ShiftChanged(bool),
    DismissRequested(DismissRequest),
    Resized {
        width: u32,
        height: u32,
    },
    DpiChanged {
        dpi: u32,
    },
    RenderRequested,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SwitcherEvent {
    CloseRequested,
    PointerMoved { x: i32, y: i32 },
    PointerLeft,
    PointerPressed { x: i32, y: i32 },
    PointerReleased { x: i32, y: i32 },
    PointerCancelled,
    Resized { width: u32, height: u32 },
    DpiChanged { dpi: u32 },
    RenderRequested,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DismissReason {
    Escape,
    OwnerActivated,
    Deactivated,
    OutsideClick,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DismissRequest {
    pub reason: DismissReason,
    pub(super) generation: usize,
}
