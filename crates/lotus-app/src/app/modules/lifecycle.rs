mod input;

use std::rc::Rc;

use input::InputRuntime;
use lotus_core::module::ModuleSet;
use lotus_core::search::SearchUsage;
use lotus_core::settings::{DockSettings, SettingsChanges};
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::DockWindow;

use super::ShellRuntime;
use super::settings::SettingsRuntime;
use crate::app::applications::ApplicationServices;
use crate::app::context_menu::ContextMenuRuntime;
use crate::app::launcher::LauncherRuntime;
use crate::app::media::MediaRuntime;
use crate::app::monitors::MonitorDocks;
use crate::app::search_usage::SearchUsageStore;
use crate::app::status::StatusRuntime;
use crate::app::switcher::SwitcherRuntime;
use crate::app::theme::theme_for;
use crate::app::{AppError, Session, SettingsPersistence};

pub(in crate::app) struct ShellServices {
    pub(in crate::app) persistence: SettingsPersistence,
    pub(in crate::app) settings: Rc<DockSettings>,
    pub(in crate::app) usage: SearchUsage,
    pub(in crate::app) usage_store: SearchUsageStore,
    pub(in crate::app) applications: ApplicationServices,
}

impl ShellRuntime {
    pub(in crate::app) fn create(
        dock: &DockWindow,
        services: ShellServices,
        session: Session,
    ) -> Result<Self, AppError> {
        let shell_effects_allowed = session.profile.integrates_shell();
        let desktop = super::desktop::DesktopServices::create(session.profile)?;
        let updates_allowed = session.mode().allows_update_operations()
            && lotus_windows::update::live_install();
        let applied = services.settings;
        let theme = theme_for(&applied);
        let mut search_window = dock.create_search_window()?;
        search_window.set_outside_click_allowed(shell_effects_allowed);
        lotus_windows::backdrop::apply_popup_settings(search_window.handle(), &applied);
        let launcher = LauncherRuntime::new(
            search_window,
            Rc::clone(&applied),
            &theme,
            services.usage,
            services.usage_store,
            services.applications.launcher_icon_client(),
            desktop.commands(),
        );
        let settings = SettingsRuntime::new(
            dock.handle(),
            updates_allowed,
            desktop.settings_mode(),
            services.applications.settings_icon_client(),
        );
        let context_menu_window = dock.create_context_menu_window()?;
        lotus_windows::backdrop::apply_context_menu_settings(
            context_menu_window.handle(),
            &applied,
        );
        let context_menu = ContextMenuRuntime::new(context_menu_window, &theme)?;
        let switcher_window = dock.create_switcher_window()?;
        lotus_windows::backdrop::apply_popup_settings(switcher_window.handle(), &applied);
        let switcher = SwitcherRuntime::new(
            switcher_window,
            Rc::clone(&applied),
            &theme,
            services.applications.switcher_icon_client(),
            services.applications.view(),
        );
        let status = StatusRuntime::new(
            [dock.create_status_window()?, dock.create_status_window()?],
            &applied,
        )?;

        let mut host = Self {
            persistence: services.persistence,
            session,
            applied,
            lifecycle: ModuleLifecycle::default(),
            desktop,
            applications: services.applications,
            launcher,
            settings,
            context_menu,
            media: MediaRuntime::new(false),
            status,
            monitors: MonitorDocks::new(shell_effects_allowed),
            switcher,
        };
        host.reconcile(dock)?;
        Ok(host)
    }

    pub(in crate::app) fn reconcile(&mut self, dock: &DockWindow) -> Result<(), AppError> {
        let previous = self.lifecycle.enabled;
        let next = ModuleSet::from_settings(&self.applied);

        if previous.search && !next.search {
            self.hide_launcher();
        }
        if previous.alt_tab && !next.alt_tab {
            self.abandon_switcher();
        }
        if previous.status && !next.status {
            self.status.set_visible(false);
        }

        let settings = &self.applied;
        if previous.media != next.media {
            self.media.set_enabled(next.media);
        }
        if self
            .lifecycle
            .input
            .configure(self.session.profile, settings, next)
            && next.alt_tab
        {
            self.switcher.hide();
        }
        self.lifecycle.enabled = next;
        dock.set_status_refresh_active(next.status && settings.show_date_time_status)?;
        Ok(())
    }

    pub(in crate::app) fn propagate_settings(
        &mut self,
        changes: SettingsChanges,
        dock: &DockWindow,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let settings = &self.applied;
        self.monitors.apply_settings(settings, changes);
        if changes.appearance {
            self.context_menu.apply_settings(settings);
        }
        if changes.launcher {
            self.launcher
                .apply_settings(settings, changes, dock, graphics)?;
        }
        if changes.switcher {
            self.switcher.apply_settings(settings, changes, graphics)?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct ModuleLifecycle {
    pub(super) enabled: ModuleSet,
    pub(super) input: InputRuntime,
}
