use std::time::Instant;

use lotus_core::input::{QueryEdit, SelectionMove};
use lotus_windows::applications::launch::application_file_location;
use lotus_windows::diagnostics::responsiveness::{LayoutOperation, METRICS};
use lotus_windows::graphics::DeviceState;
use lotus_windows::system::clock::local_time;
use lotus_windows::window::{
    DockContextRequest, DockWindow, PointerEvent, SearchEvent, SignedPoint,
};

use super::{LauncherEventOutcome, LauncherRuntime, SearchMode};
use crate::error::AppError;

impl LauncherRuntime {
    pub(crate) fn handle_event(
        &mut self,
        event: SearchEvent,
        dock: &DockWindow,
        graphics: &mut DeviceState,
    ) -> Result<LauncherEventOutcome, AppError> {
        if !self.is_visible() {
            return Ok(LauncherEventOutcome::None);
        }

        let repaint = match event {
            SearchEvent::TextInput(character) => {
                self.controller.push_character(character);
                self.refresh_results(dock, graphics)?;
                false
            }
            SearchEvent::Edit(edit) => self.edit_query(edit, dock, graphics)?,
            SearchEvent::PasteRequested => return Ok(LauncherEventOutcome::PasteRequested),
            SearchEvent::MoveSelection(direction) => self.move_selection(direction)?,
            SearchEvent::DismissRequested(request) => {
                if self.surface.accepts_dismiss(request) {
                    self.hide();
                }
                false
            }
            SearchEvent::SubmitRequested => return Ok(self.submit()),
            SearchEvent::Resized { width, height } => {
                self.surface.resize(graphics, width, height)?
            }
            SearchEvent::DpiChanged { .. } => {
                self.refresh_placement(dock, graphics)?;
                true
            }
            SearchEvent::ClockRefreshRequested => {
                self.scene.as_mut().is_some_and(|scene| {
                    scene.set_footer_time(local_time(self.settings.use_24_hour_time))
                })
            }
            SearchEvent::FocusRefreshRequested => {
                self.surface.focus_if_visible();
                false
            }
            SearchEvent::RenderRequested => true,
            SearchEvent::Pointer(event) => match event {
                PointerEvent::Moved { x, y } => {
                    self.set_hovered_result(self.result_at(x, y))
                }
                PointerEvent::Left => self.set_hovered_result(None),
                PointerEvent::LeftButtonPressed { x, y } => {
                    let row = self.result_at(x, y);
                    if let Some(scene) = &mut self.scene {
                        scene.press_result(row);
                    }
                    false
                }
                PointerEvent::Cancelled => {
                    if let Some(scene) = &mut self.scene {
                        scene.press_result(None);
                    }
                    false
                }
                PointerEvent::LeftButtonReleased { x, y, .. } => {
                    let row = self.result_at(x, y);
                    if let Some(index) = self
                        .scene
                        .as_mut()
                        .and_then(|scene| scene.release_result(row))
                    {
                        self.controller.select_index(index);
                        if self.controller.selected_index() == Some(index) {
                            return Ok(self.submit());
                        }
                    }
                    false
                }
            },
            SearchEvent::ContextMenuRequested(request) => {
                return Ok(self.file_location_context(request).map_or(
                    LauncherEventOutcome::None,
                    |(anchor, path)| LauncherEventOutcome::OpenFileLocation {
                        anchor,
                        path,
                    },
                ));
            }
        };

        if repaint {
            self.invalidate();
        }
        Ok(LauncherEventOutcome::None)
    }

    fn edit_query(
        &mut self,
        edit: QueryEdit,
        dock: &DockWindow,
        graphics: &mut DeviceState,
    ) -> Result<bool, AppError> {
        if !self.controller.edit_query(edit) {
            return Ok(false);
        }
        if matches!(edit, QueryEdit::MoveCursor(_) | QueryEdit::SelectAll)
            && let Some(scene) = &mut self.scene
        {
            scene.set_query_cursor(self.controller.query_cursor());
            return Ok(true);
        }
        self.refresh_results(dock, graphics)?;
        Ok(false)
    }

    fn move_selection(&mut self, direction: SelectionMove) -> Result<bool, AppError> {
        let start = self.controller.visible_start();
        self.controller.move_selection(direction);
        if start != self.controller.visible_start() {
            self.rebuild_scene(self.surface.dpi())?;
            return Ok(true);
        }
        Ok(self.sync_selection())
    }

    fn sync_selection(&mut self) -> bool {
        self.scene
            .as_mut()
            .is_some_and(|scene| scene.set_selected(self.controller.selected_index()))
    }

    fn result_at(&self, x: i32, y: i32) -> Option<usize> {
        let x = u32::try_from(x).ok()?;
        let y = u32::try_from(y).ok()?;
        let started = Instant::now();
        let result = self.scene.as_ref()?.layout().hit_test_result(x, y);
        METRICS.record_layout(LayoutOperation::LauncherHitTest, started.elapsed());
        result
    }

    fn set_hovered_result(&mut self, hovered: Option<usize>) -> bool {
        self.scene
            .as_mut()
            .is_some_and(|scene| scene.set_hovered(hovered))
    }

    fn file_location_context(
        &mut self,
        request: DockContextRequest,
    ) -> Option<(SignedPoint, String)> {
        let DockContextRequest::Pointer { screen, client, .. } = request else {
            return None;
        };
        if self.controller.mode() != SearchMode::Applications {
            return None;
        }
        let index = self.result_at(client.x, client.y)?;
        let entry = self.controller.results().nth(index)?;
        let path = application_file_location(&entry.launch_target, &entry.icon_source)?
            .to_string_lossy()
            .into_owned();

        if self.controller.select_index(index) && self.sync_selection() {
            self.invalidate();
        }
        Some((screen, path))
    }

    pub(crate) fn paste(
        &mut self,
        text: &str,
        dock: &DockWindow,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        if !self.is_visible() || !self.controller.insert_text(text) {
            return Ok(());
        }

        self.refresh_results(dock, graphics)
    }

    fn submit(&mut self) -> LauncherEventOutcome {
        let Some(submission) = self.controller.submission() else {
            return LauncherEventOutcome::None;
        };
        self.hide();
        LauncherEventOutcome::Submission(submission)
    }
}
