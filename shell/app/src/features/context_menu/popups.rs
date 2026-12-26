use lotus_core::window::WindowInfo;
use lotus_dock::popup::AppMenuAction;
use lotus_windows::WindowHandle;
use lotus_windows::applications::activation::foreground_task;
use lotus_windows::graphics::DeviceState;
use lotus_windows::window::{DismissReason, PopupAlignment, SignedPoint};

use crate::ShellRuntime;
use crate::error::AppError;
use crate::features::context_menu::{AppMenuOptions, ContextMenuEventOutcome, PopupOwner};
use crate::features::dock::DockRuntime;

impl ShellRuntime {
    pub(crate) fn context_menu_is_visible(&self) -> bool {
        self.context_menu.is_visible()
    }

    pub(crate) fn drain_context_menu_events_up_to(
        &mut self,
        owner: WindowHandle,
        graphics: &mut DeviceState,
        dock_model: &mut DockRuntime,
        limit: usize,
    ) -> Result<usize, AppError> {
        let volume = usize::from(self.context_menu.poll_volume());
        if volume == limit {
            return Ok(volume);
        }
        let events = self.context_menu.drain_events_up_to(limit - volume);
        let drained = events.drained_count() + volume;
        for event in events {
            let result = match self.context_menu.handle_event(event, graphics) {
                Ok(ContextMenuEventOutcome::Dismissed {
                    owner: PopupOwner::Search,
                    reason,
                }) => {
                    self.dismiss_search_popup(reason);
                    continue;
                }
                Ok(
                    ContextMenuEventOutcome::None
                    | ContextMenuEventOutcome::Dismissed { .. },
                ) => continue,
                Ok(ContextMenuEventOutcome::Invoked {
                    closed_owner,
                    action,
                }) => {
                    let result =
                        self.execute_popup_action(action, owner, graphics, dock_model);
                    if closed_owner == Some(PopupOwner::Search) {
                        self.launcher.resume_after_child_popup_if_visible(true);
                    }
                    result
                }
                Err(error) => Err(error),
            };
            if let Err(error) = result
                && !error.defer_for_graphics_recovery(graphics)
            {
                return Err(error);
            }
        }
        if drained < limit {
            match self.context_menu.publish_recent(dock_model, graphics) {
                Ok(count) => return Ok(drained + count),
                Err(error) if error.defer_for_graphics_recovery(graphics) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(drained)
    }

    fn dismiss_search_popup(&mut self, reason: DismissReason) {
        match reason {
            DismissReason::Deactivated | DismissReason::OutsideClick => {
                self.hide_launcher();
            }
            DismissReason::Escape => {
                self.launcher.resume_after_child_popup_if_visible(true);
            }
            DismissReason::OwnerActivated | DismissReason::Cancelled => {
                self.launcher.resume_after_child_popup_if_visible(false);
            }
        }
    }

    pub(crate) fn hide_context_menu(&mut self) {
        if self.context_menu.hide() == Some(PopupOwner::Search) {
            self.launcher.resume_after_child_popup_if_visible(false);
        }
    }

    pub(crate) fn open_context_menu(
        &mut self,
        anchor: SignedPoint,
        alignment: PopupAlignment,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.context_menu.open(anchor, alignment, graphics)
    }

    pub(crate) fn open_application_context_menu(
        &mut self,
        anchor: SignedPoint,
        source_index: usize,
        shift_held: bool,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let Some(item) = dock_model.item(source_index) else {
            return Ok(());
        };
        let restore = match item.windows.as_slice() {
            [window] if self.context_menu.placements.can_restore(window.key()) => {
                Some(AppMenuAction::RestorePlacement(window.key()))
            }
            _ => super::restore_group::snapshot(item).map(AppMenuAction::RestoreGroup),
        };
        self.context_menu.open_app(
            anchor,
            AppMenuOptions {
                restore,
                identity: item.id.clone(),
                windows: item.windows.iter().map(WindowInfo::key).collect(),
                pinned: item.is_pinned,
                pin_eligible: item.is_pinned
                    || item.can_pin(&self.preferences().pinned_apps),
                shift_held,
            },
            graphics,
        )?;
        self.context_menu.request_recent(dock_model, source_index);
        Ok(())
    }

    pub(crate) fn open_search_file_location_menu(
        &mut self,
        anchor: SignedPoint,
        path: String,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.launcher.suspend_for_child_popup();
        if let Err(error) = self.context_menu.open_file_location(anchor, path, graphics) {
            self.launcher.resume_after_child_popup_if_visible(true);
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn open_window_picker(
        &mut self,
        anchor: SignedPoint,
        source_index: usize,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        let foreground =
            foreground_task().and_then(|id| dock_model.tracked_key_for_window_id(id));
        let entries = dock_model.picker_windows(source_index, foreground);
        let Some(item) = dock_model.item(source_index) else {
            return Ok(());
        };
        let identity = item.id.clone();
        let style = self.applied.window_picker_style;
        self.context_menu
            .open_picker(anchor, identity, style, entries, graphics)
    }

    pub(crate) fn reconcile_visible_window_picker(
        &mut self,
        dock_model: &DockRuntime,
        graphics: &mut DeviceState,
    ) -> Result<(), AppError> {
        self.context_menu.reconcile_recent(dock_model);
        let Some(identity) = self.context_menu.picker_identity().map(str::to_owned) else {
            return Ok(());
        };
        let Some(source_index) = dock_model.source_index(&identity) else {
            lotus_windows::diagnostics::record_diagnostic(
                "activation.picker_entries_pruned",
                "window picker source disappeared during snapshot reconciliation",
            );
            self.hide_context_menu();
            return Ok(());
        };
        let foreground =
            foreground_task().and_then(|id| dock_model.tracked_key_for_window_id(id));
        let windows = dock_model.picker_windows(source_index, foreground);
        if windows.is_empty() {
            lotus_windows::diagnostics::record_diagnostic(
                "activation.picker_entries_pruned",
                "all window picker entries disappeared during snapshot reconciliation",
            );
        }
        let style = self.applied.window_picker_style;
        self.context_menu.replace_picker(style, windows, graphics)
    }
}
