mod actions;
mod assets;
mod entries;
mod surface;

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lotus_core::settings::{DockSettings, SettingsChanges};
use lotus_core::window::{TrackedWindowKey, WindowInfo};
use lotus_switcher::model::{RecentOrder, ReconcileOutcome, SwitcherSession};
use lotus_switcher::scene::SwitcherMotion;
use lotus_ui::frame::ScheduledSurface;
use lotus_ui::geometry::NonZeroPhysicalSize;
use lotus_ui::theme::Theme;
use lotus_windows::applications::activation::foreground_window;
use lotus_windows::assets::icon_hydrator::{HydratedSwitcherIcon, SwitcherIconClient};
use lotus_windows::graphics::DeviceState;
use lotus_windows::graphics::surface::HiddenSurfaceTrim;
use lotus_windows::graphics::switcher_surface::{
    SwitcherCompositionSurfaceState, clear_switcher_accent,
};
use lotus_windows::system::dialog::show_error;
use lotus_windows::window::interaction::PointerCursor;
use lotus_windows::window::{SwitcherEvent, SwitcherPlacement, SwitcherWindow, backdrop};

use self::assets::SwitcherAssets;
use crate::applications::{ApplicationView, activation};
use crate::error::AppError;
use crate::presentation::theme::theme_for;
use crate::presentation::visuals::{SwitcherHitTarget, SwitcherScene};

const TAP_GRACE: Duration = Duration::from_millis(50);
const SWITCHER_ICON_DIP: u32 = 38;
const NATIVE_ICON_SAMPLE_SCALE: u32 = 2;

pub(crate) struct SwitcherRuntime {
    window: SwitcherWindow,
    surface: Option<ScheduledSurface<SwitcherCompositionSurfaceState>>,
    trim: HiddenSurfaceTrim,
    reveal_at: Option<Instant>,
    motion: SwitcherMotion,
    presentation_ready: bool,
    scene: Option<SwitcherScene>,
    session: Option<SwitcherSession<WindowInfo>>,
    assets: SwitcherAssets,
    settings: Rc<DockSettings>,
    applications: Arc<ApplicationView>,
    recent_windows: RecentOrder<TrackedWindowKey>,
    theme: Theme,
}

impl SwitcherRuntime {
    pub(crate) fn new(
        window: SwitcherWindow,
        settings: Rc<DockSettings>,
        theme: &Theme,
        icon_hydrator: SwitcherIconClient,
        applications: Arc<ApplicationView>,
    ) -> Self {
        if settings.use_acrylic {
            clear_switcher_accent(&window);
        }
        Self {
            window,
            reveal_at: None,
            motion: SwitcherMotion::default(),
            surface: None,
            trim: HiddenSurfaceTrim::new(),
            presentation_ready: false,
            scene: None,
            session: None,
            assets: SwitcherAssets::new(icon_hydrator),
            settings,
            applications,
            recent_windows: RecentOrder::default(),
            theme: theme.clone(),
        }
    }

    pub(crate) fn begin(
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
        let eligible_foreground = foreground.and_then(|id| {
            windows
                .iter()
                .find(|window| window.id == id)
                .map(WindowInfo::key)
        });
        self.record_foreground(eligible_foreground);
        let windows = self.recent_windows.arrange(windows, WindowInfo::key);
        let Some(session) =
            SwitcherSession::begin(windows, direction, eligible_foreground.is_some())
        else {
            // An empty filtered list consumes the shortcut without activating a
            // window left over from an earlier sequence.
            self.hide();
            return Ok(());
        };
        if graphics.ready().is_none() {
            return Err(AppError::GraphicsUnavailable);
        }
        self.applications = applications;
        self.trim.cancel();
        // Foreground access is granted at entry. Show and focus the real
        // HWND immediately, deferring only its pixels until the chord is held.
        self.reveal_at = Some(Instant::now() + TAP_GRACE);
        self.motion = SwitcherMotion::default();
        self.session = Some(session);
        self.present_session(foreground, false, graphics)
    }

    pub(crate) fn record_foreground(&mut self, foreground: Option<TrackedWindowKey>) {
        if let Some(foreground) = foreground {
            self.recent_windows.record(foreground);
        }
    }

    pub(crate) fn has_pending_events(&self) -> bool {
        self.window.has_pending_events()
    }

    // Registered labels and icon bindings are unchanged on this path.
    pub(crate) fn refresh_titles(&mut self, windows: &[WindowInfo]) {
        if let Some(session) = &mut self.session {
            session.reconcile(windows, WindowInfo::key);
        }
    }

    pub(crate) fn reconcile_windows(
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
                self.refresh_scene(true, graphics)?;
            }
            ReconcileOutcome::Unchanged | ReconcileOutcome::Refreshed => {
                self.refresh_scene(true, graphics)?;
            }
        }
        Ok(())
    }

    fn refresh_scene(
        &mut self,
        preserve_input: bool,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.present_session(foreground_window(), preserve_input, graphics)
            .inspect_err(|_| self.hide())
    }

    fn present_session(
        &mut self,
        foreground: Option<lotus_core::window::WindowId>,
        preserve_input: bool,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let Some(session) = &self.session else {
            return Ok(());
        };
        let placement = SwitcherPlacement::for_window(foreground).inspect_err(|_| {
            self.window.invalidate_input();
        })?;
        let dpi = placement.dpi();
        let sources = entries::EntrySources::new(&self.applications, &self.settings);
        let items = self
            .assets
            .bind(session.items(), sampled_icon_size(dpi), &sources);
        let mut scene = SwitcherScene::new(dpi, items, session.selected_index())
            .ok_or(AppError::InvalidSwitcherScene)?;
        scene.set_theme(self.theme.clone());
        scene.set_available_size(Some(placement.maximum_size()));
        let preserve_input = preserve_input
            && self
                .scene
                .as_ref()
                .is_some_and(|previous| scene.preserve_pointer_state_from(previous));
        if !preserve_input {
            self.window.invalidate_input();
            scene.cancel_pointer_press();
        }

        let size = scene.desired_size();
        self.ensure_surface(size, graphics)?;
        if preserve_input {
            self.window.refresh_centered(&placement, size)?;
        } else {
            self.window.show_centered(&placement, size)?;
        }
        self.scene = Some(scene);
        self.reconcile_pointer();
        self.request_visible_icons();
        self.invalidate();
        Ok(())
    }

    pub(crate) fn cycle_by(&mut self, delta: i32) {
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
        if self.reveal_at.is_some() {
            return;
        }
        let Some(scene) = &mut self.scene else {
            return;
        };
        let changed = match self.window.pointer_position() {
            Some(point) => scene.pointer_move(point.x, point.y),
            None => scene.pointer_left(),
        };
        self.update_pointer_cursor();
        if changed {
            self.invalidate();
        }
    }

    fn update_pointer_cursor(&self) {
        let hovered = self.scene.as_ref().and_then(SwitcherScene::hovered);
        self.window.set_pointer_cursor(
            if matches!(hovered, Some(SwitcherHitTarget::Close(_))) {
                PointerCursor::Hand
            } else {
                PointerCursor::Arrow
            },
        );
    }

    pub(crate) fn begin_task_switch(&self) {
        if self.session.is_some() {
            self.window.begin_task_switch();
        }
    }

    pub(crate) fn commit(&mut self) {
        let selected = self
            .session
            .as_ref()
            .map(|session| session.selected().key());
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
        self.hide();
    }

    pub(crate) fn hide(&mut self) {
        // Never leave a topmost exit animation over the committed app.
        self.window.hide();
        if self.session.is_some() && self.reveal_at.is_none() {
            if self.settings.use_acrylic {
                clear_switcher_accent(&self.window);
            }
            // Clear the retained frame before the next foreground handoff.
            self.invalidate();
        }
        self.reveal_at = None;
        self.assets.unbind();
        if let Some(surface) = &self.surface {
            self.trim.schedule(surface.value().size(), Instant::now());
        }
        self.scene = None;
        self.session = None;
    }

    pub(crate) fn surface_trim_deadline(&self) -> Option<Instant> {
        // Reveal and hidden-buffer trim are mutually exclusive one-shot wakes.
        self.reveal_at.or(self.trim.deadline())
    }

    pub(crate) fn trim_hidden_surface(&mut self, now: Instant) -> Result<(), AppError> {
        if self.trim.take_due(now, self.session.is_some())
            && let Some(surface) = &mut self.surface
        {
            self.presentation_ready = false;
            surface.value_mut().resize(HiddenSurfaceTrim::warm_size())?;
        }
        Ok(())
    }

    pub(crate) fn abandon(&mut self) {
        self.hide();
        self.trim.cancel();
        self.surface = None;
        self.presentation_ready = false;
        self.assets.cancel();
    }

    pub(crate) fn drain_events_up_to(
        &self,
        limit: usize,
    ) -> lotus_windows::window::InteractionEvents<SwitcherEvent> {
        self.window.drain_events_up_to(limit)
    }

    pub(crate) fn handle_window_event(
        &mut self,
        event: SwitcherEvent,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        match event {
            SwitcherEvent::CloseRequested => self.hide(),
            SwitcherEvent::PointerMoved { x, y } => {
                if self.reveal_at.is_some() {
                    return Ok(());
                }
                let Some(scene) = &mut self.scene else {
                    return Ok(());
                };
                if scene.pointer_move(x, y) {
                    self.update_pointer_cursor();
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
                if self.reveal_at.is_none()
                    && let Some(scene) = &mut self.scene
                {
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
                if self.session.is_some()
                    && let Some(size) = NonZeroPhysicalSize::new(width, height)
                {
                    self.resize_surface(size, graphics)?;
                }
            }
            SwitcherEvent::DpiChanged { .. } => {
                self.refresh_scene(false, graphics)?;
            }
            SwitcherEvent::RenderRequested => self.invalidate(),
        }
        Ok(())
    }

    pub(crate) fn apply_settings(
        &mut self,
        settings: &Rc<DockSettings>,
        changes: SettingsChanges,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.settings = Rc::clone(settings);
        if changes.appearance {
            self.theme = theme_for(settings);
            if self.session.is_some() && self.reveal_at.is_none() {
                backdrop::apply_popup_settings(self.window.handle(), settings);
            }
        }
        if changes.icons {
            self.assets.reset();
        }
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
                self.refresh_scene(true, graphics)?;
            }
        }
        Ok(())
    }

    pub(crate) fn drain_hydrated_icons(
        &mut self,
        results: impl IntoIterator<Item = HydratedSwitcherIcon>,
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
