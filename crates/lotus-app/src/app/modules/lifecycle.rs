mod input;

use input::InputRuntime;
use lotus_core::module::{ModuleId, ModuleSet};
use lotus_core::search::SearchUsage;
use lotus_core::settings::DockSettings;
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::DockWindow;

use super::ModuleHost;
use super::settings::SettingsRuntime;
use crate::app::applications::ApplicationServices;
use crate::app::context_menu::ContextMenuRuntime;
use crate::app::dock::DockRuntime;
use crate::app::launcher::LauncherRuntime;
use crate::app::media::MediaRuntime;
use crate::app::monitors::MonitorDocks;
use crate::app::search_usage::SearchUsageStore;
use crate::app::status::StatusRuntime;
use crate::app::switcher::SwitcherRuntime;
use crate::app::theme::theme_for;
use crate::app::{AppError, Session};

pub(in crate::app) struct ModuleHostServices {
    pub(in crate::app) usage: SearchUsage,
    pub(in crate::app) usage_store: SearchUsageStore,
    pub(in crate::app) applications: ApplicationServices,
}

impl ModuleHost {
    pub(in crate::app) fn create(
        dock: &DockWindow,
        dock_model: &mut DockRuntime,
        services: ModuleHostServices,
        session: Session,
        updates_allowed: bool,
    ) -> Result<Self, AppError> {
        let shell_effects_allowed = session.integrates_shell();
        let mut search_window = dock.create_search_window()?;
        search_window.set_outside_click_allowed(shell_effects_allowed);
        dock_model.attach_icon_hydrator(services.applications.dock_icon_client());
        lotus_windows::backdrop::apply_search_settings(
            search_window.handle(),
            dock_model.settings(),
        );
        let launcher = LauncherRuntime::new(
            search_window,
            dock_model.settings().clone(),
            &theme_for(dock_model.settings()),
            services.usage,
            services.usage_store,
            services.applications.launcher_icon_client(),
            if session == Session::Standalone {
                lotus_search::command::CommandSet::Standalone
            } else {
                lotus_search::command::CommandSet::Desktop
            },
        );
        let settings = SettingsRuntime::new(
            dock.handle(),
            updates_allowed,
            shell_effects_allowed,
            services.applications.settings_icon_client(),
        );
        let context_menu_window = dock.create_context_menu_window()?;
        lotus_windows::backdrop::apply_context_menu_settings(
            context_menu_window.handle(),
            dock_model.settings(),
        );
        let context_menu = ContextMenuRuntime::new(
            context_menu_window,
            &theme_for(dock_model.settings()),
        )?;
        let switcher_window = dock.create_switcher_window()?;
        lotus_windows::backdrop::apply_popup_settings(
            switcher_window.handle(),
            dock_model.settings(),
        );
        let switcher = SwitcherRuntime::new(
            switcher_window,
            dock_model.settings(),
            &theme_for(dock_model.settings()),
            services.applications.switcher_icon_client(),
            services.applications.view(),
        );
        let status = StatusRuntime::new(
            [dock.create_status_window()?, dock.create_status_window()?],
            dock_model.settings(),
        )?;

        let mut host = Self {
            lifecycle: ModuleLifecycle::new(session),
            desktop: (session == Session::Standalone)
                .then(lotus_windows::desktop::StandaloneDesktop::default),
            applications: services.applications,
            launcher,
            settings,
            context_menu,
            media: MediaRuntime::new(false),
            status,
            monitors: MonitorDocks::new(shell_effects_allowed),
            switcher,
        };
        host.reconcile(dock, dock_model.settings())?;
        Ok(host)
    }

    pub(in crate::app) fn reconcile(
        &mut self,
        dock: &DockWindow,
        settings: &DockSettings,
    ) -> Result<(), AppError> {
        let transition = self.lifecycle.transition(settings);

        if transition.disabled(ModuleId::Search) {
            self.hide_launcher();
        }
        if transition.disabled(ModuleId::AltTab) {
            self.abandon_switcher();
        }
        if transition.disabled(ModuleId::Status) {
            self.status.set_visible(false);
        }

        self.media.set_enabled(transition.enabled(ModuleId::Media));
        dock.set_status_refresh_active(
            transition.enabled(ModuleId::Status) && settings.show_date_time_status,
        )?;
        if self
            .lifecycle
            .input
            .configure(self.lifecycle.session, settings, transition.next)
            && transition.enabled(ModuleId::AltTab)
        {
            self.switcher.hide();
        }
        self.lifecycle.enabled = transition.next;
        Ok(())
    }

    pub(in crate::app) fn propagate_settings(
        &mut self,
        settings: &DockSettings,
        dock: &DockWindow,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.launcher.apply_settings(settings, dock, graphics)?;
        self.context_menu.apply_settings(settings);
        self.switcher.apply_settings(settings, graphics)?;
        Ok(())
    }
}

pub(super) struct ModuleLifecycle {
    session: Session,
    enabled: ModuleSet,
    pub(super) input: InputRuntime,
}

struct LifecycleTransition {
    previous: ModuleSet,
    next: ModuleSet,
}

impl LifecycleTransition {
    const fn disabled(&self, module: ModuleId) -> bool {
        self.previous.contains(module) && !self.next.contains(module)
    }

    const fn enabled(&self, module: ModuleId) -> bool {
        self.next.contains(module)
    }
}

impl ModuleLifecycle {
    fn new(session: Session) -> Self {
        Self {
            session,
            enabled: ModuleSet::default(),
            input: InputRuntime::default(),
        }
    }

    fn transition(&self, settings: &DockSettings) -> LifecycleTransition {
        let next = if self.is_setup() {
            ModuleSet::default()
        } else {
            ModuleSet::from_settings(settings)
        };

        LifecycleTransition {
            previous: self.enabled,
            next,
        }
    }

    pub(super) const fn standalone(&self) -> bool {
        matches!(self.session, Session::Standalone)
    }

    pub(super) const fn is_setup(&self) -> bool {
        matches!(self.session, Session::Setup)
    }

    pub(super) const fn is_enabled(&self, module: ModuleId) -> bool {
        self.enabled.contains(module)
    }
}
