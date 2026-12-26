use lotus_core::application::{ApplicationKey, LaunchSpec, is_shared_host_executable};
use lotus_core::dock::DockItem;
use lotus_core::window::{TrackedWindowKey, WindowInfo};
use lotus_windows::applications::jump_list::RecentMenu;
use lotus_windows::graphics::DeviceState;

use super::ContextMenuRuntime;
use crate::error::AppError;
use crate::features::dock::DockRuntime;

#[derive(PartialEq)]
struct Source {
    identity: String,
    app_id: String,
    windows: Vec<TrackedWindowKey>,
    launch: LaunchSpec,
}

impl Source {
    fn resolve(items: &[DockItem], index: usize) -> Option<Self> {
        let item = items.get(index)?;
        let id = item.app_user_model_id.as_deref()?;
        let launch = item.launch.as_ref()?;
        if !id.contains('!')
            || !matches!(&item.application_key, ApplicationKey::Registered(key) if key.eq_ignore_ascii_case(id))
            || launch.arguments.is_some()
            || !same_target(item, launch, id)
            || !item
                .windows
                .iter()
                .all(|window| window_id(window) == Some(id))
            || items.iter().enumerate().any(|(i, other)| {
                i != index
                    && (other.id.eq_ignore_ascii_case(&item.id) || claims_id(other, id))
            })
        {
            return None;
        }
        let mut windows = item.windows.iter().map(WindowInfo::key).collect::<Vec<_>>();
        windows.sort_unstable();
        Some(Self {
            identity: item.id.clone(),
            app_id: id.to_owned(),
            launch: launch.clone(),
            windows,
        })
    }

    fn current(&self, dock: &DockRuntime) -> bool {
        dock.source_index(&self.identity)
            .and_then(|index| Self::resolve(dock.items(), index))
            .as_ref()
            == Some(self)
    }
}

fn apps_folder_id(target: &str) -> Option<&str> {
    let (prefix, value) = target.split_once('\\')?;
    prefix
        .eq_ignore_ascii_case("shell:AppsFolder")
        .then_some(value)
}

fn same_target(item: &DockItem, launch: &LaunchSpec, id: &str) -> bool {
    if let Some(target) = apps_folder_id(&launch.target) {
        // A closed pin can identify the package directly. The native worker
        // still requires its exact registered file handler before reading Recent.
        return target == id && (item.is_pinned || item.is_running());
    }
    // Before catalog hydration running_launch can supply the actual EXE.
    // Only accept a direct target corroborated by every OS package identity.
    // It never becomes the history key or an activation command.
    let path = std::path::Path::new(&launch.target);
    item.is_running()
        && path.is_absolute()
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        && !is_shared_host_executable(&launch.target)
        && item.windows.iter().all(|window| {
            window.executable_path == path
                && window
                    .application_facts
                    .process_app_user_model_id
                    .as_deref()
                    == Some(id)
        })
}

// The tracker gets the original package ID via GetApplicationUserModelId.
// It must agree with every explicit window property and the AppsFolder target.
fn window_id(window: &WindowInfo) -> Option<&str> {
    let facts = &window.application_facts;
    let id = facts.reliable_id()?;
    observed_ids(window).all(|value| value == id).then_some(id)
}

fn observed_ids(window: &WindowInfo) -> impl Iterator<Item = &str> {
    let facts = &window.application_facts;
    [
        facts.window_app_user_model_id.as_deref(),
        facts.process_app_user_model_id.as_deref(),
    ]
    .into_iter()
    .flatten()
}

fn claims_id(item: &DockItem, id: &str) -> bool {
    let key = match &item.application_key {
        ApplicationKey::Registered(value) => Some(value.as_str()),
        _ => None,
    };
    let target = item
        .launch
        .as_ref()
        .and_then(|launch| apps_folder_id(&launch.target));
    [
        Some(item.id.as_str()),
        key,
        target,
        item.app_user_model_id.as_deref(),
    ]
    .into_iter()
    .flatten()
    .chain(item.windows.iter().flat_map(observed_ids))
    .any(|value| value.eq_ignore_ascii_case(id))
}

pub(super) struct Recent {
    source: Source,
    menu: RecentMenu,
    displayed: bool,
}

impl Recent {
    pub(super) fn pending(&self, pressed: bool) -> bool {
        self.menu.revoked() || (!pressed && !self.displayed && self.menu.labels().is_some())
    }
}

impl ContextMenuRuntime {
    pub(super) fn request_recent(&mut self, dock: &DockRuntime, index: usize) {
        if let Some(source) = Source::resolve(dock.items(), index)
            && let Some(menu) = RecentMenu::request(
                source.app_id.clone(),
                self.theme.interface_font.clone(),
                self.scene.dpi(),
            )
        {
            self.recent = Some(Recent {
                source,
                menu,
                displayed: false,
            });
        }
    }

    pub(crate) fn reconcile_recent(&mut self, dock: &DockRuntime) {
        if self
            .recent
            .as_ref()
            .is_some_and(|r| r.menu.revoked() || !r.source.current(dock))
        {
            self.hide();
        }
    }

    pub(super) fn publish_recent(
        &mut self,
        dock: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<usize, AppError> {
        if !self
            .recent
            .as_ref()
            .is_some_and(|recent| recent.pending(self.surface.pointer_pressed()))
            || self.surface.has_pending_events()
        {
            return Ok(0);
        }
        self.reconcile_recent(dock);
        let (Some(recent), Some(session)) = (&mut self.recent, &self.session) else {
            return Ok(1);
        };
        if let Some(labels) = recent.menu.labels() {
            self.scene.prepend_recent(self.generation, labels);
            recent.displayed = true;
            // Resizing changes hit targets. Invalidate queued native interaction.
            if let Err(error) = self.surface.prepare(
                session.anchor,
                session.alignment,
                &mut self.scene,
                graphics,
                false,
            ) {
                self.hide();
                return Err(error);
            }
            self.invalidate();
        }
        Ok(1)
    }

    pub(super) fn select_recent(
        &mut self,
        dock: &DockRuntime,
        identity: &str,
        generation: u64,
        index: usize,
    ) {
        if generation != self.generation
            || !self
                .recent
                .as_ref()
                .is_some_and(|r| r.displayed && r.source.identity == identity)
        {
            return;
        }
        let recent = self.recent.take();
        self.hide();
        if let Some(recent) = recent
            && recent.source.current(dock)
        {
            recent.menu.select(index);
        }
    }
}
