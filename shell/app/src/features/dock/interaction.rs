use std::time::Instant;

use lotus_core::dock::DockItem;
use lotus_core::window::{TrackedWindowKey, WindowId, WindowInfo};
use lotus_dock::popup::order_picker_windows;
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_windows::WindowHandle;
use lotus_windows::applications::activation::{
    ActivationError, foreground_window, task_foreground,
};
use lotus_windows::diagnostics::responsiveness::LayoutOperation;
use lotus_windows::system::dialog::show_error;
use lotus_windows::window::{DockEvent, DockSurface};

use super::NATIVE_ICON_SAMPLE_SCALE;
use super::pointer::{DockAction, DockSource};
use super::projection::media_source_matches_item;
use crate::applications::activation;
use crate::features::dock::DockRuntime;
use crate::presentation::visuals::{DockHitTarget, DockIcon, NativePickerWindow};

impl DockRuntime {
    pub(crate) fn hit_test(&self, x: i32, y: i32) -> Option<DockHitTarget> {
        super::pointer::hit_test(&self.scene, x, y, LayoutOperation::DockHitTest)
    }

    pub(crate) fn item(&self, source_index: usize) -> Option<&DockItem> {
        self.model.items().get(source_index)
    }

    pub(crate) fn source_index(&self, identity: &str) -> Option<usize> {
        lotus_dock::model::source_index_for_identity(self.model.items(), identity)
    }

    pub(crate) fn source_index_for_key(&self, key: TrackedWindowKey) -> Option<usize> {
        self.model
            .items()
            .iter()
            .position(|item| item.windows.iter().any(|window| window.key() == key))
    }

    pub(crate) fn tracked_key_for_window_id(
        &self,
        id: WindowId,
    ) -> Option<TrackedWindowKey> {
        self.model
            .items()
            .iter()
            .flat_map(|item| item.windows.iter())
            .find(|window| window.id == id)
            .map(WindowInfo::key)
    }

    pub(crate) fn open_new(&self, source_index: usize, owner: WindowHandle) {
        let Some(item) = self.model.items().get(source_index) else {
            return;
        };
        if let Err(error) = activation::launch(item) {
            show_error(
                owner,
                "Lotus",
                &format!("Lotus could not open {}.\n\n{error}", item.display_name),
            );
        }
    }

    pub(crate) fn picker_windows(
        &self,
        source_index: usize,
        foreground: Option<TrackedWindowKey>,
    ) -> Vec<NativePickerWindow> {
        let Some(item) = self.model.items().get(source_index) else {
            return Vec::new();
        };
        let recent = self
            .recent_windows
            .get(&item.id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let ordered = order_picker_windows(&item.windows, foreground, recent);

        let size = self
            .scene
            .icon_size_pixels()
            .saturating_mul(NATIVE_ICON_SAMPLE_SCALE);
        let icon = self
            .assets
            .hydrated_icon(item, &self.settings, size)
            .map_or(
                DockIcon::Embedded(EmbeddedIcon::FluentOpen),
                DockIcon::Raster,
            );
        ordered
            .into_iter()
            .map(|window| {
                let key = window.key();
                NativePickerWindow {
                    key,
                    title: if window.title.trim().is_empty() {
                        item.display_name.clone()
                    } else {
                        window.title
                    },
                    icon: icon.clone(),
                    active: Some(key) == foreground,
                }
            })
            .collect()
    }

    pub(crate) fn record_window_activation(
        &mut self,
        source_index: usize,
        window: TrackedWindowKey,
    ) {
        let Some(item) = self.model.items().get(source_index) else {
            return;
        };
        if !item
            .windows
            .iter()
            .any(|candidate| candidate.key() == window)
        {
            return;
        }
        let recent = self.recent_windows.entry(item.id.clone()).or_default();
        if recent.first() == Some(&window) {
            return;
        }
        recent.retain(|candidate| *candidate != window);
        recent.insert(0, window);
        self.mark_changed();
    }

    pub(crate) fn record_foreground(&mut self, window: Option<WindowId>) {
        let Some(window) = window else {
            return;
        };
        let member = self
            .model
            .items()
            .iter()
            .enumerate()
            .find_map(|(index, item)| {
                item.windows
                    .iter()
                    .find(|candidate| candidate.id == window)
                    .map(|candidate| (index, candidate.key()))
            });
        if let Some((source_index, key)) = member {
            self.record_window_activation(source_index, key);
        }
    }

    pub(crate) fn prune_recent_windows(&mut self, windows: &[WindowInfo]) {
        self.recent_windows.retain(|_, recent| {
            recent.retain(|key| windows.iter().any(|window| window.key() == *key));
            !recent.is_empty()
        });
    }

    pub(crate) fn media_application(
        &self,
        source_id: &str,
    ) -> Option<(usize, DockItem, Option<TrackedWindowKey>)> {
        self.model
            .items()
            .iter()
            .enumerate()
            .find(|(_, item)| {
                media_source_matches_item(source_id, item, self.applications.catalog())
            })
            .map(|(index, item)| {
                let preferred = self.recent_windows.get(&item.id).and_then(|recent| {
                    recent
                        .iter()
                        .copied()
                        .find(|key| item.windows.iter().any(|window| window.key() == *key))
                });
                (index, item.clone(), preferred)
            })
    }

    pub(crate) fn pointer_moved(&mut self, x: i32, y: i32) -> bool {
        let target = self.hit_test(x, y);
        self.interaction
            .pointer_moved(&mut self.scene, target, x, y)
    }

    pub(crate) fn cancel_pointer(&mut self) -> bool {
        self.interaction.cancel(&mut self.scene)
    }

    pub(crate) fn resolve_input(
        &mut self,
        event: DockEvent,
        surface: &DockSurface,
    ) -> (bool, Option<DockAction>) {
        DockSource::Primary.resolve(
            event,
            &mut self.scene,
            &mut self.interaction,
            surface,
            self.interaction_revision,
        )
    }

    pub(crate) fn shortcut_item(&self, position: usize) -> Option<usize> {
        self.scene
            .items()
            .iter()
            .filter(|item| !item.is_exiting())
            .nth(position)
            .map(lotus_dock::scene::DockItem::source_index)
    }

    pub(crate) fn cycle_windows(
        &mut self,
        source_index: usize,
        owner: WindowHandle,
        delta: i32,
    ) -> bool {
        let Some(item) = self
            .model
            .items()
            .get(source_index)
            .filter(|item| item.windows.len() > 1)
        else {
            self.cycle = super::cycle::WindowCycle::default();
            return false;
        };
        let foreground = || {
            task_foreground(item, foreground_window())
                .and_then(|id| item.windows.iter().find(|w| w.id == id))
                .map(WindowInfo::key)
        };
        let recent = self
            .recent_windows
            .get(&item.id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let Some(key) =
            self.cycle
                .target(owner, item, recent, foreground, delta, Instant::now())
        else {
            return false;
        };
        match activation::activate_exact(key) {
            Ok(activation::ActivationOutcome::Focused(window)) => {
                self.record_window_activation(source_index, window);
                true
            }
            Ok(activation::ActivationOutcome::Requested) => {
                self.cycle.requested(key);
                true
            }
            Ok(activation::ActivationOutcome::ForegroundDenied) => {
                record_foreground_denied();
                false
            }
            Ok(_) => false,
            Err(error) => {
                lotus_windows::diagnostics::record_error("activation.dock_cycle", &error);
                false
            }
        }
    }

    pub(crate) fn activate_item(&mut self, source_index: usize, owner: WindowHandle) {
        let foreground = foreground_window();
        let Some(item) = self.model.items().get(source_index) else {
            return;
        };
        match activation::activate_application(item, foreground) {
            Ok(outcome) => {
                if let Some(window) = outcome.focused_key() {
                    self.record_window_activation(source_index, window);
                } else if matches!(outcome, activation::ActivationOutcome::ForegroundDenied)
                {
                    record_foreground_denied();
                }
            }
            Err(error) => {
                lotus_windows::diagnostics::record_error(
                    "activation.dock_application",
                    &error,
                );
                // A denied window toggle must not block the dock heartbeat
                // and suspend unrelated shell shortcuts while a dialog is open.
                if matches!(
                    error,
                    ActivationError::PresentationDenied { .. }
                        | ActivationError::MinimizeDelivery { .. }
                ) {
                    return;
                }
                show_error(
                    owner,
                    "Lotus",
                    &format!("Lotus could not activate {}.\n\n{error}", item.display_name),
                );
            }
        }
    }
}

fn record_foreground_denied() {
    lotus_windows::diagnostics::record_diagnostic(
        "activation.dock_foreground_denied",
        "Windows denied a dock foreground request",
    );
}
