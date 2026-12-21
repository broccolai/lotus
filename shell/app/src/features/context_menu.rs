mod actions;
mod popups;
mod recent;
mod surface;

use lotus_core::settings::{DockSettings, WindowPickerStyle};
use lotus_ui::frame::FramePass;
use lotus_ui::theme::Theme;
use lotus_windows::graphics::{DeviceRecovery, DeviceState};
use lotus_windows::window::{
    ContextMenuEvent, ContextMenuWindow, DismissReason, PopupAlignment, SelectionDirection,
    SignedPoint,
};

use self::surface::ContextMenuSurface;
use crate::error::AppError;
use crate::presentation::theme::theme_for;
use crate::presentation::visuals::{
    ContextMenuAction, ContextMenuScene, NativePickerWindow, PopupAction,
};

pub(crate) struct ContextMenuRuntime {
    surface: ContextMenuSurface,
    scene: ContextMenuScene,
    theme: Theme,
    session: Option<PopupSession>,
    recent: Option<recent::Recent>,
    generation: u64,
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
            || self.recent.as_ref().is_some_and(recent::Recent::pending)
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
            surface: ContextMenuSurface::new(window),
            scene,
            theme: theme.clone(),
            session: None,
            recent: None,
            generation: 0,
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

        let fallback = Icon::Embedded(EmbeddedIcon::FluentTray);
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
        self.surface
            .prepare(*anchor, *alignment, &mut scene, graphics, preserve_input)?;
        self.scene = scene;
        self.invalidate();
        Ok(())
    }

    fn show_scene(
        &mut self,
        mut scene: ContextMenuScene,
        session: PopupSession,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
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
        self.scene = scene;
        self.generation = self.generation.wrapping_add(1);
        self.session = Some(session);
        self.invalidate();
        self.surface.show();
        Ok(())
    }

    pub(crate) fn hide(&mut self) -> Option<PopupOwner> {
        let session = self.session.take()?;
        self.surface.hide();
        self.recent = None;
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
        self.surface.discard();
    }

    pub(crate) fn recover_surface(
        &mut self,
        device: &DeviceRecovery<'_>,
    ) -> Result<(), AppError> {
        self.surface.recover(device)
    }

    pub(crate) fn render_frame(&mut self, pass: &mut FramePass) -> Result<(), AppError> {
        self.surface
            .render_frame(pass, &self.scene, self.is_visible())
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

    pub(crate) fn handle_event(
        &mut self,
        event: ContextMenuEvent,
    ) -> Result<ContextMenuEventOutcome, AppError> {
        if !self.is_visible() {
            return Ok(ContextMenuEventOutcome::None);
        }
        let action = match event {
            ContextMenuEvent::PointerMoved { x, y } => {
                if self.scene.pointer_move(x, y) {
                    self.invalidate();
                }
                None
            }
            ContextMenuEvent::PointerLeft => {
                if self.scene.pointer_left() {
                    self.invalidate();
                }
                None
            }
            ContextMenuEvent::PointerReleased { x, y } => {
                if self.scene.pointer_scroll(x, y) {
                    self.invalidate();
                    None
                } else {
                    self.scene.pointer_action(x, y)
                }
            }
            ContextMenuEvent::ContextRequested(request) => {
                use lotus_windows::window::DockContextRequest;
                let target = match request {
                    DockContextRequest::Pointer { client, .. } => {
                        self.scene.pointer_action(client.x, client.y)
                    }
                    DockContextRequest::Keyboard { .. } => self.scene.selected_action(),
                };
                target.filter(|action| matches!(action, PopupAction::Tray { .. }))
            }
            ContextMenuEvent::SelectionRequested => self.scene.selected_action(),
            ContextMenuEvent::MoveSelection(direction) => {
                if self
                    .scene
                    .move_selection(direction == SelectionDirection::Next)
                {
                    self.invalidate();
                }
                None
            }
            ContextMenuEvent::Scroll(direction) => {
                if self.scene.scroll(direction == SelectionDirection::Next) {
                    self.invalidate();
                }
                None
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
                if self.scene.set_dpi(dpi) {
                    let desired = self.scene.desired_size();
                    self.surface.resize_to_scene(desired)?;
                }
                self.invalidate();
                None
            }
            ContextMenuEvent::RenderRequested => {
                self.invalidate();
                None
            }
        };
        let Some(mut action) = action else {
            return Ok(ContextMenuEventOutcome::None);
        };
        if let PopupAction::Tray { gesture, .. } = &mut action {
            use lotus_dock::popup::TrayGesture;
            use lotus_windows::window::DockContextRequest;
            *gesture = match event {
                ContextMenuEvent::SelectionRequested => TrayGesture::Select,
                ContextMenuEvent::ContextRequested(DockContextRequest::Keyboard {
                    ..
                }) => TrayGesture::ShortcutMenu,
                ContextMenuEvent::ContextRequested(_) => TrayGesture::RightClick,
                _ => TrayGesture::Click,
            };
        }
        // Power reuses the anchor. Tray callbacks need foreground permission
        // from the still-active popup before the action closes it. Recent
        // checks the current session before taking its single-use channel.
        let closed_owner = if matches!(
            action,
            PopupAction::System(ContextMenuAction::RequestShutdown)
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
        Ok(ContextMenuEventOutcome::Invoked {
            closed_owner,
            action,
        })
    }
}
