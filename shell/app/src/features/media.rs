use lotus_media::{MediaHitTarget, MediaModel, MediaWidgetAction};
use lotus_windows::graphics::DeviceState;
use lotus_windows::media::{MediaCommand, MediaController, MediaEvent, MediaSessionId};
use lotus_windows::system::dialog::show_error;
use lotus_windows::window::DockWindow;

use crate::ShellRuntime;
use crate::applications::activation;
use crate::error::AppError;
use crate::features::dock::DockRuntime;
use crate::presentation::PresentationChange;

pub(crate) struct MediaRuntime {
    controller: Option<MediaController>,
    enabled: bool,
    model: MediaModel,
    session: Option<MediaSessionId>,
}

impl MediaRuntime {
    pub(crate) fn new(enabled: bool) -> Self {
        let mut runtime = Self {
            controller: None,
            enabled: false,
            model: MediaModel::default(),
            session: None,
        };
        runtime.set_enabled(enabled);
        runtime
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if enabled
            && self
                .controller
                .as_ref()
                .is_none_or(|controller| !controller.is_running())
        {
            match MediaController::start() {
                Ok(controller) => self.controller = Some(controller),
                Err(error) => {
                    lotus_windows::diagnostics::record_error("media.enable", &error);
                    self.controller = None;
                }
            }
        } else if let Some(controller) = &self.controller {
            controller.set_enabled(enabled);
        }
        if !enabled {
            self.session = None;
            let _ = self.model.replace(None);
        }
    }

    pub(crate) fn drain(&mut self, dock: &mut DockRuntime) -> bool {
        if !self.enabled {
            return dock.replace_media(None);
        }
        let Some(controller) = &self.controller else {
            return dock.replace_media(None);
        };
        if !controller.is_running() {
            self.session = None;
            let _ = self.model.replace(None);
            return dock.replace_media(None);
        }
        let mut changed = false;
        for event in controller.drain_events() {
            match event {
                MediaEvent::Snapshot(snapshot) => {
                    let (session, snapshot) = snapshot.map_or((None, None), |observed| {
                        (Some(observed.session), Some(observed.snapshot))
                    });
                    changed |= self.session != session;
                    self.session = session;
                    changed |= self.model.replace(snapshot);
                }
                MediaEvent::Unavailable(error) => {
                    lotus_windows::diagnostics::record_diagnostic(
                        "media.unavailable",
                        &error,
                    );
                    changed |= self.session.take().is_some();
                    changed |= self.model.replace(None);
                }
            }
        }
        changed && self.refresh(dock)
    }

    pub(crate) fn refresh(&self, dock: &mut DockRuntime) -> bool {
        dock.replace_media(self.model.snapshot().zip(self.session))
    }

    pub(crate) fn activate(
        &self,
        target: MediaHitTarget,
        dock: &mut DockRuntime,
        owner: lotus_windows::WindowHandle,
    ) {
        let Some(action) = self.model.action(target) else {
            return;
        };
        match action {
            MediaWidgetAction::FocusSource => {
                let Some(snapshot) = self.model.snapshot() else {
                    return;
                };
                let Some((source_index, item, preferred)) =
                    dock.media_application(&snapshot.source_id)
                else {
                    return;
                };
                match activation::focus_application(&item, preferred) {
                    Ok(outcome) => {
                        if let Some(window) = outcome.focused_key() {
                            dock.record_window_activation(source_index, window);
                        } else if matches!(
                            outcome,
                            activation::ActivationOutcome::ForegroundDenied
                        ) {
                            lotus_windows::diagnostics::record_diagnostic(
                                "activation.media_foreground_denied",
                                "Windows denied a media-source foreground request",
                            );
                        }
                    }
                    Err(error) => {
                        lotus_windows::diagnostics::record_error(
                            "activation.media_source",
                            &error,
                        );
                        show_error(
                            owner,
                            "Lotus media",
                            &format!(
                                "Lotus could not focus the media application.\n\n{error}"
                            ),
                        );
                    }
                }
            }
            MediaWidgetAction::Previous => self.execute(MediaCommand::Previous),
            MediaWidgetAction::Play => self.execute(MediaCommand::Play),
            MediaWidgetAction::Pause => self.execute(MediaCommand::Pause),
            MediaWidgetAction::Next => self.execute(MediaCommand::Next),
        }
    }

    fn execute(&self, command: MediaCommand) {
        if let (Some(controller), Some(session)) = (&self.controller, self.session)
            && let Err(error) = controller.execute(session, command)
        {
            lotus_windows::diagnostics::record_error("media.command", &error);
        }
    }
}

impl ShellRuntime {
    pub(crate) fn refresh_media(&mut self, dock_model: &mut DockRuntime) -> bool {
        if self.lifecycle.enabled.media {
            self.media.refresh(dock_model)
        } else {
            self.media.drain(dock_model)
        }
    }

    pub(crate) fn drain_media(
        &mut self,
        dock: &DockWindow,
        model: &mut DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<PresentationChange, AppError> {
        if !self.media.drain(model) {
            return Ok(PresentationChange::None);
        }
        let settings = &self.applied;
        if settings.media_zone == settings.dock_zone {
            return Ok(PresentationChange::Dock);
        }
        self.status
            .sync_media(dock, settings, model.media(), graphics)?;
        Ok(PresentationChange::Frame)
    }
}
