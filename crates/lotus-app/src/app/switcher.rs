use std::collections::BTreeSet;
use std::sync::Arc;

use lotus_core::settings::DockSettings;
use lotus_core::window::{TrackedWindowKey, WindowInfo};
use lotus_switcher::model::{RecentOrder, ReconcileOutcome, SwitcherSession};
use lotus_ui::frame::ScheduledSurface;
use lotus_ui::geometry::NonZeroPhysicalSize;
use lotus_ui::theme::Theme;
use lotus_windows::dialog::show_error;
use lotus_windows::graphics::DeviceState;
use lotus_windows::graphics::switcher_surface::SwitcherCompositionSurfaceState;
use lotus_windows::icon_hydrator::SwitcherIconClient;
use lotus_windows::interaction::PointerCursor;
use lotus_windows::window::{SwitcherEvent, SwitcherPlacement, SwitcherWindow};

use crate::app::applications::ApplicationView;
use crate::app::theme::theme_for;
use crate::app::visuals::{SwitcherHitTarget, SwitcherScene};
use crate::app::{AppError, activation};

mod assets;
mod entries;
mod surface;

use self::assets::SwitcherAssets;

const SWITCHER_ICON_DIP: u32 = 38;
const NATIVE_ICON_SAMPLE_SCALE: u32 = 2;

pub(super) struct SwitcherRuntime {
    window: SwitcherWindow,
    surface: Option<ScheduledSurface<SwitcherCompositionSurfaceState>>,
    presentation_ready: bool,
    scene: Option<SwitcherScene>,
    session: Option<SwitcherSession<WindowInfo>>,
    assets: SwitcherAssets,
    settings: DockSettings,
    applications: Arc<ApplicationView>,
    recent_windows: RecentOrder<TrackedWindowKey>,
    theme: Theme,
}

impl SwitcherRuntime {
    pub(super) fn new(
        window: SwitcherWindow,
        settings: &DockSettings,
        theme: &Theme,
        icon_hydrator: SwitcherIconClient,
        applications: Arc<ApplicationView>,
    ) -> Self {
        Self {
            window,
            surface: None,
            presentation_ready: false,
            scene: None,
            session: None,
            assets: SwitcherAssets::new(icon_hydrator),
            settings: settings.clone(),
            applications,
            recent_windows: RecentOrder::default(),
            theme: theme.clone(),
        }
    }

    pub(super) fn begin(
        &mut self,
        direction: lotus_switcher::model::Direction,
        foreground: Option<lotus_core::window::WindowId>,
        windows: &[WindowInfo],
        applications: Arc<ApplicationView>,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let windows = windows
            .iter()
            .filter(|window| {
                !executable_is_hidden(window, &self.settings.hidden_executables)
            })
            .cloned()
            .collect::<Vec<_>>();
        self.record_foreground(foreground.and_then(|id| {
            windows
                .iter()
                .find(|window| window.id == id)
                .map(WindowInfo::key)
        }));
        let windows = self.recent_windows.arrange(windows, WindowInfo::key);
        let Some(session) = SwitcherSession::begin(windows, direction) else {
            return Ok(());
        };
        if self.surface.is_none() && graphics.ready().is_none() {
            return Err(AppError::GraphicsUnavailable);
        }
        self.applications = applications;
        self.session = Some(session);
        self.rebuild_scene(self.window.dpi())?;
        self.show_centered_for_scene(foreground, false)?;
        self.ensure_surface(graphics)?;
        self.request_visible_icons();
        self.invalidate();
        Ok(())
    }

    pub(super) fn record_foreground(&mut self, foreground: Option<TrackedWindowKey>) {
        if let Some(foreground) = foreground {
            self.recent_windows.record(foreground);
        }
    }

    pub(super) fn owns_window(&self, window: lotus_windows::WindowHandle) -> bool {
        self.window.handle() == window
    }

    pub(super) fn has_pending_events(&self) -> bool {
        self.window.has_pending_events()
    }

    pub(super) fn reconcile_windows(
        &mut self,
        windows: &[WindowInfo],
        applications: Arc<ApplicationView>,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let applications_changed = !Arc::ptr_eq(&self.applications, &applications);
        self.applications = applications;
        let live_windows = windows.iter().map(WindowInfo::key).collect::<BTreeSet<_>>();
        self.assets.retain_live_windows(&live_windows);
        self.recent_windows.retain(&live_windows);
        let Some(session) = &mut self.session else {
            return Ok(());
        };
        let visible = windows.iter().filter(|window| {
            !executable_is_hidden(window, &self.settings.hidden_executables)
        });
        let outcome = session.reconcile(visible, WindowInfo::key);
        match outcome {
            ReconcileOutcome::Unchanged if !applications_changed => {}
            ReconcileOutcome::Empty { removed } => {
                lotus_windows::diagnostics::record_diagnostic(
                    "activation.switcher_entries_pruned",
                    &format!("{removed} Alt+Tab entries disappeared before commit"),
                );
                self.hide();
            }
            ReconcileOutcome::Pruned { removed } => {
                lotus_windows::diagnostics::record_diagnostic(
                    "activation.switcher_entries_pruned",
                    &format!(
                        "{removed} Alt+Tab entries disappeared during an active session"
                    ),
                );
                self.refresh_scene(graphics)?;
            }
            ReconcileOutcome::Unchanged | ReconcileOutcome::Refreshed => {
                self.refresh_scene(graphics)?;
            }
        }
        Ok(())
    }

    fn refresh_scene(&mut self, graphics: &mut DeviceState) -> Result<(), AppError> {
        let preserve_input = self.rebuild_scene(self.window.dpi())?;
        self.recenter_visible_window(preserve_input)?;
        self.ensure_surface(graphics)?;
        self.request_visible_icons();
        self.invalidate();
        Ok(())
    }

    fn recenter_visible_window(&mut self, preserve_input: bool) -> Result<(), AppError> {
        let foreground = lotus_windows::activation::foreground_window();
        self.show_centered_for_scene(foreground, preserve_input)
    }

    fn show_centered_for_scene(
        &mut self,
        foreground: Option<lotus_core::window::WindowId>,
        mut preserve_input: bool,
    ) -> Result<(), AppError> {
        if !preserve_input {
            self.window.invalidate_input();
        }
        let placement = SwitcherPlacement::for_window(foreground).inspect_err(|_| {
            if preserve_input {
                self.window.invalidate_input();
            }
        })?;
        let current_dpi = self
            .scene
            .as_ref()
            .ok_or(AppError::InvalidSwitcherScene)?
            .dpi();
        if placement.dpi() != current_dpi {
            self.rebuild_scene(placement.dpi())?;
            preserve_input = false;
        }
        let scene = self.scene.as_mut().ok_or(AppError::InvalidSwitcherScene)?;
        preserve_input &= !scene.set_available_size(Some(placement.maximum_size()));
        if preserve_input {
            self.window
                .refresh_centered(&placement, scene.desired_size())?;
        } else {
            self.window
                .show_centered(&placement, scene.desired_size())?;
        }
        self.reconcile_pointer();
        Ok(())
    }

    pub(super) fn cycle_by(&mut self, delta: i32) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.cycle_by(delta);
        if let Some(scene) = &mut self.scene {
            let previous = scene.visible_range_with_margin(0);
            scene.set_selected(session.selected_index());
            if scene.visible_range_with_margin(0) != previous {
                self.window.invalidate_viewport_input();
            }
        }
        self.reconcile_pointer();
        self.request_visible_icons();
        self.invalidate();
    }

    fn reconcile_pointer(&mut self) {
        let Some(scene) = &mut self.scene else {
            return;
        };
        let changed = match self.window.pointer_position() {
            Some(point) => scene.pointer_move(point.x, point.y),
            None => scene.pointer_left(),
        };
        self.window.set_pointer_cursor(
            if matches!(scene.hovered(), Some(SwitcherHitTarget::Close(_))) {
                PointerCursor::Hand
            } else {
                PointerCursor::Arrow
            },
        );
        if changed {
            self.invalidate();
        }
    }

    pub(super) fn commit(&mut self) {
        let selected = self
            .session
            .as_ref()
            .map(|session| session.selected().key());
        self.hide();
        if let Some(selected) = selected {
            match activation::activate_exact(selected) {
                Ok(outcome) => {
                    if let Some(key) = outcome.focused_key() {
                        self.recent_windows.record(key);
                    } else if matches!(
                        outcome,
                        activation::ActivationOutcome::ForegroundDenied
                    ) {
                        lotus_windows::diagnostics::record_diagnostic(
                            "activation.switcher_foreground_denied",
                            "Windows denied the committed Alt+Tab foreground change",
                        );
                    }
                }
                Err(error) => {
                    lotus_windows::diagnostics::record_error(
                        "alt_tab.switch_window",
                        &error,
                    );
                }
            }
        }
    }

    pub(super) fn hide(&mut self) {
        self.window.hide();
        self.assets.unbind();
        self.scene = None;
        self.session = None;
    }

    pub(super) fn abandon(&mut self) {
        self.hide();
        self.surface = None;
        self.presentation_ready = false;
        self.assets.cancel();
    }

    pub(super) fn drain_events_up_to(
        &self,
        limit: usize,
    ) -> lotus_windows::window::InteractionEvents<SwitcherEvent> {
        self.window.drain_events_up_to(limit)
    }

    pub(super) fn handle_window_event(
        &mut self,
        event: SwitcherEvent,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        match event {
            SwitcherEvent::CloseRequested => self.hide(),
            SwitcherEvent::PointerMoved { x, y } => {
                let Some(scene) = &mut self.scene else {
                    return Ok(());
                };
                let target = scene.hit_test(x, y);
                self.window.set_pointer_cursor(
                    if matches!(target, Some(SwitcherHitTarget::Close(_))) {
                        PointerCursor::Hand
                    } else {
                        PointerCursor::Arrow
                    },
                );
                if scene.pointer_move(x, y) {
                    self.invalidate();
                }
            }
            SwitcherEvent::PointerLeft => {
                self.window.set_pointer_cursor(PointerCursor::Arrow);
                if self.scene.as_mut().is_some_and(SwitcherScene::pointer_left) {
                    self.invalidate();
                }
            }
            SwitcherEvent::PointerPressed { x, y } => {
                if let Some(scene) = &mut self.scene {
                    scene.pointer_press(x, y);
                }
            }
            SwitcherEvent::PointerCancelled => {
                if let Some(scene) = &mut self.scene {
                    scene.cancel_pointer_press();
                }
            }
            SwitcherEvent::PointerReleased { x, y } => {
                let target = self
                    .scene
                    .as_mut()
                    .and_then(|scene| scene.pointer_release(x, y));
                if let Some(window) = target {
                    let key = self
                        .session
                        .as_ref()
                        .and_then(|session| {
                            session
                                .items()
                                .iter()
                                .find(|candidate| candidate.key() == window)
                        })
                        .map(WindowInfo::key);
                    self.hide();
                    if let Some(key) = key
                        && let Err(error) = activation::request_close(key, false)
                    {
                        lotus_windows::diagnostics::record_error(
                            "activation.switcher_close",
                            &error,
                        );
                        show_error(
                            self.window.handle(),
                            "Lotus",
                            &format!("Lotus could not close that window.\n\n{error}"),
                        );
                    }
                }
            }
            SwitcherEvent::Resized { width, height } => {
                if let Some(size) = NonZeroPhysicalSize::new(width, height) {
                    self.resize_surface(size, graphics)?;
                }
            }
            SwitcherEvent::DpiChanged { dpi } => {
                self.rebuild_scene(dpi)?;
                if self.scene.is_some() {
                    self.recenter_visible_window(false)?;
                    self.ensure_surface(graphics)?;
                }
                self.request_visible_icons();
                self.invalidate();
            }
            SwitcherEvent::RenderRequested => self.invalidate(),
        }
        Ok(())
    }

    pub(super) fn rebuild_scene(&mut self, dpi: u32) -> Result<bool, AppError> {
        let Some(session) = &self.session else {
            return Ok(false);
        };
        let sources = entries::EntrySources::new(&self.applications, &self.settings);
        let items = self
            .assets
            .bind(session.items(), sampled_icon_size(dpi), &sources);
        let mut next = SwitcherScene::new(dpi, items, session.selected_index());
        let mut preserve_input = false;
        if let Some(scene) = &mut next {
            let _ = scene.set_theme(self.theme.clone());
            if let Some(previous) = &self.scene {
                scene.set_available_size(previous.available_size());
                preserve_input = scene.preserve_pointer_state_from(previous);
            }
        }
        self.scene = next;
        if self.scene.is_none() {
            return Err(AppError::InvalidSwitcherScene);
        }
        Ok(preserve_input)
    }

    pub(super) fn apply_settings(
        &mut self,
        settings: &DockSettings,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.theme = theme_for(settings);
        self.settings.clone_from(settings);
        self.assets.reset();
        lotus_windows::backdrop::apply_popup_settings(self.window.handle(), settings);
        if let Some(session) = &mut self.session {
            if matches!(
                session.retain(|window| !executable_is_hidden(
                    window,
                    &settings.hidden_executables
                )),
                ReconcileOutcome::Empty { .. }
            ) {
                self.hide();
            } else {
                self.refresh_scene(graphics)?;
            }
        }
        Ok(())
    }

    pub(super) fn drain_hydrated_icons(
        &mut self,
        results: impl IntoIterator<Item = lotus_windows::icon_hydrator::HydratedSwitcherIcon>,
    ) -> bool {
        let changed = self.assets.drain(results, &mut self.scene);
        if changed {
            self.invalidate();
        }
        changed
    }
}

impl SwitcherRuntime {
    fn request_visible_icons(&mut self) {
        if let Some(scene) = &self.scene {
            self.assets.request_visible(scene);
        }
    }
}

fn sampled_icon_size(dpi: u32) -> u32 {
    lotus_ui::geometry::DpiScale::from_system(dpi)
        .physical(SWITCHER_ICON_DIP)
        .saturating_mul(NATIVE_ICON_SAMPLE_SCALE)
}

fn executable_is_hidden(window: &WindowInfo, hidden: &[String]) -> bool {
    if hidden.is_empty() {
        return false;
    }
    let identity = window.application_identity();
    hidden
        .iter()
        .any(|candidate| identity.has_executable_alias(candidate))
}
