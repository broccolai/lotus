mod applications;
mod desktop;
mod input;
mod launcher;
mod lifecycle;
mod monitors;
mod popups;
mod presentation;
pub(in crate::app) mod settings;
mod status;
mod switcher;

pub(in crate::app) use lifecycle::ModuleHostServices;
use settings::SettingsRuntime;

use crate::app::applications::ApplicationServices;
use crate::app::context_menu::ContextMenuRuntime;
use crate::app::launcher::LauncherRuntime;
use crate::app::media::MediaRuntime;
use crate::app::monitors::MonitorDocks;
use crate::app::status::StatusRuntime;
use crate::app::switcher::SwitcherRuntime;

// A dock redraw also schedules the frame that presents auxiliary surfaces.
#[derive(Clone, Copy, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(in crate::app) enum PresentationChange {
    #[default]
    None,
    Frame,
    Dock,
}

impl PresentationChange {
    const fn from_changes(dock: bool, auxiliary: bool) -> Self {
        if dock {
            Self::Dock
        } else if auxiliary {
            Self::Frame
        } else {
            Self::None
        }
    }
}

pub(super) struct ModuleHost {
    lifecycle: lifecycle::ModuleLifecycle,
    desktop: desktop::DesktopServices,
    applications: ApplicationServices,
    launcher: LauncherRuntime,
    settings: SettingsRuntime,
    context_menu: ContextMenuRuntime,
    media: MediaRuntime,
    status: StatusRuntime,
    monitors: MonitorDocks,
    switcher: SwitcherRuntime,
}

impl ModuleHost {
    pub(in crate::app) fn has_pending_window_events(&self) -> bool {
        self.launcher.has_pending_events()
            || self.context_menu.has_pending_events()
            || self.status.has_pending_events()
    }
}
