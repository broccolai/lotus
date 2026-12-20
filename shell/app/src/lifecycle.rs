use std::rc::Rc;

use lotus_core::settings::{DockSettings, ModuleSet, SettingsChanges};
use lotus_search::usage::SearchUsage;
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::{DockWindow, backdrop};

use super::settings::SettingsRuntime;
use crate::ShellRuntime;
use crate::applications::ApplicationServices;
use crate::error::AppError;
use crate::features::context_menu::ContextMenuRuntime;
use crate::features::media::MediaRuntime;
use crate::features::search::LauncherRuntime;
use crate::features::search::usage::UsageHistory;
use crate::features::status::StatusRuntime;
use crate::features::switcher::SwitcherRuntime;
use crate::input::worker::InputRuntime;
use crate::presentation::monitors::MonitorDocks;
use crate::presentation::theme::theme_for;
use crate::session::Session;
use crate::settings::persistence::SettingsPersistence;

pub(crate) struct ShellServices {
    pub(crate) persistence: SettingsPersistence,
    pub(crate) settings: Rc<DockSettings>,
    pub(crate) usage: SearchUsage,
    pub(crate) usage_store: UsageHistory,
    pub(crate) applications: ApplicationServices,
}

impl ShellRuntime {
    pub(crate) fn create(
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
        backdrop::apply_popup_settings(search_window.handle(), &applied);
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
        backdrop::apply_context_menu_settings(context_menu_window.handle(), &applied);
        let context_menu = ContextMenuRuntime::new(context_menu_window, &theme)?;
        let switcher_window = dock.create_switcher_window()?;
        backdrop::apply_popup_settings(switcher_window.handle(), &applied);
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

    pub(crate) fn reconcile(&mut self, dock: &DockWindow) -> Result<(), AppError> {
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

    pub(crate) fn propagate_settings(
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

    pub(crate) fn has_pending_window_events(&self) -> bool {
        self.launcher.has_pending_events()
            || self.context_menu.has_pending_events()
            || self.status.has_pending_events()
    }
}
