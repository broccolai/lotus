mod applications;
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

pub(super) struct ModuleHost {
    lifecycle: lifecycle::ModuleLifecycle,
    desktop: Option<lotus_windows::desktop::StandaloneDesktop>,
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
    pub(in crate::app) fn toggle_desktop(&mut self, owner: lotus_windows::WindowHandle) {
        if let Some(desktop) = &mut self.desktop {
            let view = self.applications.view();
            desktop.toggle(view.assignments().by_window.keys().copied());
        } else {
            use crate::app::system_actions::{SystemAction, execute_system_action};
            execute_system_action(SystemAction::ShowDesktop, owner);
        }
    }

    pub(in crate::app) fn has_pending_window_events(&self) -> bool {
        self.launcher.has_pending_events()
            || self.context_menu.has_pending_events()
            || self.status.has_pending_events()
    }
}
