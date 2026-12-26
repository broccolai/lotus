mod actions;
mod controls;
mod peek;
mod popups;
mod preview_move;
mod recent;
mod restore_group;
mod surface;

use lotus_core::settings::{DockSettings, WindowPickerStyle};
use lotus_dock::popup::TrayGesture;
use lotus_ui::frame::FramePass;
use lotus_ui::theme::Theme;
use lotus_windows::graphics::{DeviceRecovery, DeviceState};
use lotus_windows::window::{
    ContextMenuEvent, ContextMenuWindow, DismissReason, DockContextRequest, PopupAlignment,
    SelectionDirection, SignedPoint,
};

use self::surface::ContextMenuSurface;
use crate::error::AppError;
use crate::presentation::theme::theme_for;
use crate::presentation::visuals::{
    ContextMenuAction, ContextMenuScene, NativePickerWindow, PopupAction,
};

pub(crate) struct ContextMenuRuntime {
    peek: peek::Peek,
    preview_move: preview_move::PreviewMove,
    picker_press: Option<PopupAction>,
    pub(crate) placements: crate::presentation::monitors::placement::WindowPlacements,
    surface: ContextMenuSurface,
    scene: ContextMenuScene,
    theme: Theme,
    session: Option<PopupSession>,
    recent: Option<recent::Recent>,
    volume: Option<lotus_windows::desktop::VolumeReply>,
    generation: u64,
    tray_press: Option<TrayPress>,
}

struct TrayPress {
    token: u64,
    secondary: bool,
}

struct PopupSession {
    owner: PopupOwner,
    anchor: SignedPoint,
    alignment: PopupAlignment,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum PopupOwner {
    Dock,
    Picker(String),
    Search,
}

pub(crate) struct AppMenuOptions {
    pub(crate) restore: Option<lotus_dock::popup::AppMenuAction>,
    pub(crate) identity: String,
    pub(crate) windows: std::sync::Arc<[lotus_core::window::TrackedWindowKey]>,
    pub(crate) pinned: bool,
    pub(crate) pin_eligible: bool,
    pub(crate) shift_held: bool,
}

pub(crate) enum ContextMenuEventOutcome {
    None,
    Dismissed {
        owner: PopupOwner,
        reason: DismissReason,
    },
    Invoked {
        closed_owner: Option<PopupOwner>,
        action: PopupAction,
    },
}

impl ContextMenuRuntime {
    pub(crate) fn has_pending_events(&self) -> bool {
        self.surface.has_pending_events()
            || self
                .volume
                .as_ref()
                .is_some_and(|slot| slot.get().is_some())
            || self
                .recent
                .as_ref()
                .is_some_and(|recent| recent.pending(self.surface.pointer_pressed()))
    }

    pub(crate) const fn is_visible(&self) -> bool {
        self.session.is_some()
    }

    pub(crate) fn diagnostic_surface_state(&self) -> (bool, bool, bool) {
        let (dirty, animating) = self.surface.diagnostic_state();
        (dirty, animating, self.is_visible())
    }

    pub(crate) fn new(window: ContextMenuWindow, theme: &Theme) -> Result<Self, AppError> {
        let mut scene = ContextMenuScene::system(window.dpi())
            .ok_or(AppError::InvalidContextMenuScene)?;
        let _ = scene.set_theme(theme.clone());
        Ok(Self {
            peek: peek::Peek::default(),
            preview_move: preview_move::PreviewMove::default(),
            picker_press: None,
            placements: crate::presentation::monitors::placement::WindowPlacements::new(),
            surface: ContextMenuSurface::new(window),
            scene,
            theme: theme.clone(),
            session: None,
            recent: None,
            volume: None,
            generation: 0,
            tray_press: None,
        })
    }

    pub(crate) fn apply_settings(&mut self, settings: &DockSettings) {
        let theme = theme_for(settings);
        if self.recent.is_some() && self.theme.interface_font != theme.interface_font {
            self.hide();
        }
        self.theme = theme;
        let _ = self.scene.set_theme(self.theme.clone());
        self.surface.apply_settings(settings);
    }

    pub(crate) fn open(
        &mut self,
        anchor: SignedPoint,
        alignment: PopupAlignment,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let scene = ContextMenuScene::system(self.surface.dpi())
            .ok_or(AppError::InvalidContextMenuScene)?;
        self.show_scene(
            scene,
            PopupSession {
                owner: PopupOwner::Dock,
                anchor,
                alignment,
            },
            graphics,
        )
    }

    pub(crate) fn handle(&self) -> lotus_windows::WindowHandle {
        self.surface.handle()
    }

    pub(crate) fn open_tray(
        &mut self,
        anchor: SignedPoint,
        area: &lotus_windows::desktop::NotificationArea,
        reveal: bool,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        use lotus_dock::popup::TrayItem;
        use lotus_ui::embedded_icon::EmbeddedIcon;
        use lotus_ui::icon::Icon;

        let fallback = Icon::Embedded(EmbeddedIcon::Tray);
        let items = area
            .items(reveal)
            .into_iter()
            .map(|item| TrayItem {
                token: item.token,
                title: if item.title.is_empty() {
                    "Background app".to_owned()
                } else {
                    item.title
                },
                icon: item.artwork.map_or_else(|| fallback.clone(), Icon::Raster),
            })
            .collect::<Vec<_>>();
        let scene = ContextMenuScene::tray(self.surface.dpi(), items)
            .ok_or(AppError::InvalidContextMenuScene)?;
        self.show_scene(
            scene,
            PopupSession {
                owner: PopupOwner::Dock,
                anchor,
                alignment: PopupAlignment::End,
            },
            graphics,
        )
    }

    pub(crate) fn open_app(
        &mut self,
        anchor: SignedPoint,
        options: AppMenuOptions,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let scene = ContextMenuScene::app(
            self.surface.dpi(),
            options.identity,
            options.windows,
            options.pinned,
            options.pin_eligible,
            options.shift_held,
            options.restore,
        )
        .ok_or(AppError::InvalidContextMenuScene)?;
        self.show_scene(
            scene,
            PopupSession {
                owner: PopupOwner::Dock,
                anchor,
                alignment: PopupAlignment::Center,
            },
            graphics,
        )
    }

    pub(crate) fn open_file_location(
        &mut self,
        anchor: SignedPoint,
        path: String,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let scene = ContextMenuScene::file_location(self.surface.dpi(), path)
            .ok_or(AppError::InvalidContextMenuScene)?;
        self.show_scene(
            scene,
            PopupSession {
                owner: PopupOwner::Search,
                anchor,
                alignment: PopupAlignment::Start,
            },
            graphics,
        )
    }

    pub(crate) fn open_power(
        &mut self,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let session = self
            .session
            .as_ref()
            .ok_or(AppError::InvalidContextMenuScene)?;
        let scene = ContextMenuScene::power(self.surface.dpi())
            .ok_or(AppError::InvalidContextMenuScene)?;
        self.show_scene(
            scene,
            PopupSession {
                owner: PopupOwner::Dock,
                anchor: session.anchor,
                alignment: session.alignment,
            },
            graphics,
        )
    }

    pub(crate) fn open_picker(
        &mut self,
        anchor: SignedPoint,
        identity: String,
        style: WindowPickerStyle,
        windows: Vec<NativePickerWindow>,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let scene = ContextMenuScene::picker(self.surface.dpi(), style, windows)
            .ok_or(AppError::InvalidContextMenuScene)?;
        self.show_scene(
            scene,
            PopupSession {
                owner: PopupOwner::Picker(identity),
                anchor,
                alignment: PopupAlignment::Center,
            },
            graphics,
        )
    }

    pub(crate) fn picker_identity(&self) -> Option<&str> {
        match &self.session.as_ref()?.owner {
            PopupOwner::Picker(identity) => Some(identity),
            _ => None,
        }
    }

    pub(crate) fn close_search_popup(&mut self) {
        if matches!(
            self.session.as_ref().map(|session| &session.owner),
            Some(PopupOwner::Search)
        ) {
            let _ = self.hide();
        }
    }

    pub(crate) fn replace_picker(
        &mut self,
        style: WindowPickerStyle,
        windows: Vec<NativePickerWindow>,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let Some(PopupSession {
            owner: PopupOwner::Picker(_),
            anchor,
            alignment,
        }) = &self.session
        else {
            return Ok(());
        };
        if windows.is_empty() {
            let _ = self.hide();
            return Ok(());
        }
        let mut scene = ContextMenuScene::picker(self.surface.dpi(), style, windows)
            .ok_or(AppError::InvalidContextMenuScene)?;
        let _ = scene.set_theme(self.theme.clone());
        let preserve_input = scene.preserve_picker_state(&self.scene);
        if !preserve_input {
            self.preview_move.cancel();
            self.picker_press = None;
        }
        self.surface
            .prepare(*anchor, *alignment, &mut scene, graphics, preserve_input)?;
        self.scene = scene;
        if self.surface.resizing() {
            self.cancel_picker_input();
        } else {
            self.preview_move.reconcile(&self.scene);
            self.reconcile_peek();
        }
        self.invalidate();
        Ok(())
    }

    fn show_scene(
        &mut self,
        mut scene: ContextMenuScene,
        session: PopupSession,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.cancel_picker_input();
        if self.recent.is_some() {
            self.hide();
        }
        let _ = scene.set_theme(self.theme.clone());
        // Publish input targets and their owner together, after native placement succeeds.
        self.surface.prepare(
            session.anchor,
            session.alignment,
            &mut scene,
            graphics,
            false,
        )?;
        self.volume = None;
        self.scene = scene;
        self.generation = self.generation.wrapping_add(1);
        self.tray_press = None;
        self.session = Some(session);
        self.invalidate();
        self.surface.show();
        Ok(())
    }

    fn cancel_picker_input(&mut self) {
        self.preview_move.cancel();
        self.cancel_peek();
        self.scene.end_volume_drag(None);
        self.picker_press = None;
    }
    pub(crate) fn hide(&mut self) -> Option<PopupOwner> {
        self.cancel_picker_input();
        let session = self.session.take()?;
        self.tray_press = None;
        self.surface.hide();
        self.recent = None;
        self.volume = None;
        if self.scene.clear_recent() {
            // Do not reuse a composition buffer containing private labels.
            self.surface.discard();
        }
        let _ = self.scene.pointer_left();
        Some(session.owner)
    }

    pub(crate) fn invalidate(&mut self) {
        self.surface.invalidate();
    }

    pub(crate) fn discard_surface(&mut self) {
        self.cancel_picker_input();
        self.surface.discard();
    }

    pub(crate) fn recover_surface(
        &mut self,
        device: &DeviceRecovery<'_>,
    ) -> Result<(), AppError> {
        self.surface.recover(device)
    }

    pub(crate) fn render_frame(&mut self, pass: &mut FramePass) -> Result<(), AppError> {
        self.advance_peek();
        let visible = self.is_visible();
        let result = self.surface.render_frame(pass, &mut self.scene, visible);
        if result.is_err() {
            self.cancel_peek();
        } else {
            self.reconcile_peek();
        }
        result
    }

    pub(crate) fn resize(&mut self, width: u32, height: u32) -> Result<(), AppError> {
        self.surface.resize(width, height)
    }

    pub(crate) fn drain_events_up_to(
        &self,
        limit: usize,
    ) -> lotus_windows::window::InteractionEvents<ContextMenuEvent> {
        self.surface.drain_events_up_to(limit)
    }

    fn release_action(
        &mut self,
        client: SignedPoint,
        screen: Option<SignedPoint>,
        secondary: bool,
    ) -> Option<PopupAction> {
        let press = self.tray_press.take();
        let picker_press = self.picker_press.take();
        if let Some(action) = self.scene.end_volume_drag((!secondary).then_some(client.x)) {
            return Some(action);
        }
        if !secondary && self.scene.pointer_scroll(client.x, client.y) {
            self.invalidate();
            return None;
        }
        let mut action = self.scene.pointer_action(client.x, client.y)?;
        if (self.picker_identity().is_some() || matches!(action, PopupAction::Control(_)))
            && picker_press.as_ref() != Some(&action)
        {
            return None;
        }
        if let PopupAction::Tray { token, gesture, .. } = &mut action {
            let pressed = press?;
            if pressed.token != *token || pressed.secondary != secondary {
                return None;
            }
            let SignedPoint {
                x: screen_x,
                y: screen_y,
            } = screen?;
            *gesture = if secondary {
                TrayGesture::RightClick { screen_x, screen_y }
            } else {
                TrayGesture::Click { screen_x, screen_y }
            };
        } else if secondary {
            return None;
        }
        Some(action)
    }

    fn keyboard_shortcut_menu(&mut self) -> Option<PopupAction> {
        self.tray_press = None;
        let mut action = self.scene.selected_action()?;
        let PopupAction::Tray { gesture, .. } = &mut action else {
            return None;
        };
        *gesture = TrayGesture::ShortcutMenu;
        Some(action)
    }

    fn picker_input(&mut self, event: ContextMenuEvent) {
        if matches!(
            event,
            ContextMenuEvent::PointerReleased { .. } | ContextMenuEvent::PointerLeft
        ) {
            self.invalidate();
        }
        if self.picker_identity().is_some() {
            if self.surface.resizing() || self.preview_move_active() {
                self.cancel_peek();
            } else {
                self.peek_event(&event);
            }
        }
        match event {
            ContextMenuEvent::PointerPressed {
                x,
                y,
                secondary: false,
            } => self.picker_press = self.scene.pointer_action(x, y),
            ContextMenuEvent::PointerMoved { .. }
            | ContextMenuEvent::PointerReleased { .. } => (),
            _ => self.picker_press = None,
        }
    }

    pub(crate) fn handle_event(
        &mut self,
        event: ContextMenuEvent,
        graphics: &mut DeviceState,
    ) -> Result<ContextMenuEventOutcome, AppError> {
        if !self.is_visible() {
            return Ok(ContextMenuEventOutcome::None);
        }
        self.picker_input(event);
        if let Some(outcome) = self.handle_preview_move(event) {
            return Ok(outcome);
        }
        let action = match event {
            ContextMenuEvent::PointerPressed { x, y, secondary } => {
                if !secondary && self.scene.begin_volume_drag(x, y) {
                    self.invalidate();
                }
                self.tray_press = self
                    .scene
                    .tray_token_at(x, y)
                    .map(|token| TrayPress { token, secondary });
                None
            }
            ContextMenuEvent::PointerMoved { x, y } => {
                if self.scene.drag_volume(x) || self.scene.pointer_move(x, y) {
                    self.invalidate();
                }
                None
            }
            ContextMenuEvent::PointerLeft => {
                self.tray_press = None;
                if self.scene.pointer_left() {
                    self.invalidate();
                }
                None
            }
            ContextMenuEvent::PointerReleased { x, y, screen } => {
                self.release_action(SignedPoint { x, y }, screen, false)
            }
            ContextMenuEvent::ContextRequested(DockContextRequest::Pointer {
                client,
                screen,
                ..
            }) => self.release_action(client, Some(screen), true),
            ContextMenuEvent::ContextRequested(DockContextRequest::Keyboard { .. }) => {
                self.keyboard_shortcut_menu()
            }
            ContextMenuEvent::SelectionRequested => self.scene.selected_action(),
            ContextMenuEvent::MoveSelection(direction) => {
                if self.surface.resizing() {
                    self.surface.finish_resize(&mut self.scene)?;
                    self.invalidate();
                }
                self.tray_press = None;
                if self
                    .scene
                    .move_selection(direction == SelectionDirection::Next)
                {
                    self.invalidate();
                }
                None
            }
            ContextMenuEvent::Scroll(direction) => {
                self.tray_press = None;
                if let Some(step) = self
                    .scene
                    .volume_step(direction == SelectionDirection::Previous)
                {
                    Some(step)
                } else {
                    if self.scene.scroll(direction == SelectionDirection::Next) {
                        self.invalidate();
                    }
                    None
                }
            }
            ContextMenuEvent::ShiftChanged(held) => {
                if self.scene.set_shift_held(held) {
                    self.invalidate();
                }
                None
            }
            ContextMenuEvent::DismissRequested(request) => {
                if self.surface.accepts_dismiss(request)
                    && let Some(owner) = self.hide()
                {
                    return Ok(ContextMenuEventOutcome::Dismissed {
                        owner,
                        reason: request.reason,
                    });
                }
                None
            }
            ContextMenuEvent::Resized { width, height } => {
                self.resize(width, height)?;
                self.invalidate();
                None
            }
            ContextMenuEvent::DpiChanged { dpi } => {
                self.scene.end_volume_drag(None);
                self.tray_press = None;
                if self.scene.dpi() != dpi
                    && let Some(session) = &self.session
                {
                    self.surface.prepare(
                        session.anchor,
                        session.alignment,
                        &mut self.scene,
                        graphics,
                        false,
                    )?;
                }
                self.invalidate();
                None
            }
            ContextMenuEvent::RenderRequested => {
                self.invalidate();
                None
            }
        };
        let Some(action) = action else {
            return Ok(ContextMenuEventOutcome::None);
        };
        Ok(self.invoke_action(action))
    }

    fn invoke_action(&mut self, action: PopupAction) -> ContextMenuEventOutcome {
        // Power reuses the anchor. Tray callbacks need foreground permission
        // from the still-active popup before the action closes it. Recent
        // checks the current session before taking its single-use channel.
        let closed_owner = if matches!(
            action,
            PopupAction::System(ContextMenuAction::RequestShutdown)
                | PopupAction::Control(lotus_dock::popup::Control::Volume(_))
                | PopupAction::Tray { .. }
                | PopupAction::App {
                    action: lotus_dock::popup::AppMenuAction::Recent { .. },
                    ..
                }
        ) {
            None
        } else {
            self.hide()
        };
        ContextMenuEventOutcome::Invoked {
            closed_owner,
            action,
        }
    }
}
