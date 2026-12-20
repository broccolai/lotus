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

use std::rc::Rc;

pub(in crate::app) use lifecycle::ShellServices;
use lotus_core::settings::DockSettings;
use settings::SettingsRuntime;

use super::{Session, SettingsPersistence};
use crate::app::applications::ApplicationServices;
use crate::app::context_menu::ContextMenuRuntime;
use crate::app::launcher::LauncherRuntime;
use crate::app::media::MediaRuntime;
use crate::app::monitors::MonitorDocks;
use crate::app::status::StatusRuntime;
use crate::app::switcher::SwitcherRuntime;

// A dock redraw also schedules the frame that presents auxiliary surfaces.
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(in crate::app) enum PresentationChange {
    #[default]
    None,
    Frame,
    Dock,
}

impl PresentationChange {
    pub(in crate::app) const fn requests_frame(self) -> bool {
        !matches!(self, Self::None)
    }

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

pub(super) struct ShellRuntime {
    pub(super) persistence: SettingsPersistence,
    pub(super) session: Session,
    applied: Rc<DockSettings>,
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

impl ShellRuntime {
    pub(super) fn publish_preferences(
        &mut self,
        settings: DockSettings,
    ) -> Rc<DockSettings> {
        self.applied = Rc::new(settings);
        Rc::clone(&self.applied)
    }

    pub(super) fn auto_hide_enabled(&self) -> bool {
        self.session.profile.integrates_shell() && self.applied.auto_hide_dock
    }

    pub(super) fn preferences(&self) -> &DockSettings {
        &self.applied
    }

    pub(in crate::app) fn has_pending_window_events(&self) -> bool {
        self.launcher.has_pending_events()
            || self.context_menu.has_pending_events()
            || self.status.has_pending_events()
    }
}
