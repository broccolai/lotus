pub(crate) mod frame;
pub(crate) mod layout;
pub(crate) mod monitors;
pub(crate) mod render;
mod surfaces;
pub(crate) mod theme;
pub(crate) mod visuals;

#[repr(u32)]
#[derive(Clone, Copy)]
pub(super) enum PresentationSurface {
    Dock = 0,
    Launcher = 1,
    ContextMenu = 2,
    Switcher = 4,
    Status = 5,
    Monitors = 6,
}

impl PresentationSurface {
    pub(super) const fn bit(self) -> u32 {
        1 << self as u32
    }
}

// A dock redraw also schedules the frame that presents auxiliary surfaces.
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(crate) enum PresentationChange {
    #[default]
    None,
    Frame,
    Dock,
}

impl PresentationChange {
    pub(crate) const fn requests_frame(self) -> bool {
        !matches!(self, Self::None)
    }

    pub(crate) const fn from_changes(dock: bool, auxiliary: bool) -> Self {
        if dock {
            Self::Dock
        } else if auxiliary {
            Self::Frame
        } else {
            Self::None
        }
    }
}
