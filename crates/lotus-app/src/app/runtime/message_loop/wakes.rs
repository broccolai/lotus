use lotus_windows::icon_hydrator::is_icon_hydration_wake;
use lotus_windows::media::is_media_wake;
use lotus_windows::search_catalog::is_search_catalog_wake;
use lotus_windows::update::is_update_wake;

use super::MessageLoop;
use super::timing::MessageTiming;
use crate::app::AppError;
use crate::app::modules::PresentationChange;

#[derive(Clone, Copy)]
pub(super) struct WakeEvents {
    search_catalog: bool,
    update: bool,
    media: bool,
    icon_hydration: bool,
}

impl WakeEvents {
    pub(super) const fn any(self) -> bool {
        self.search_catalog || self.update || self.media || self.icon_hydration
    }

    pub(super) fn from_message(message: u32) -> Self {
        Self {
            search_catalog: is_search_catalog_wake(message),
            update: is_update_wake(message),
            media: is_media_wake(message),
            icon_hydration: is_icon_hydration_wake(message),
        }
    }
}

impl MessageLoop<'_, '_> {
    pub(super) fn process_wakes(
        &mut self,
        wakes: WakeEvents,
        timing: &mut MessageTiming,
    ) -> Result<bool, AppError> {
        let wake_started = std::time::Instant::now();
        let mut specialized = std::time::Duration::ZERO;
        let mut change = PresentationChange::None;
        let previous_size = self.dock_model.scene().desired_size();
        if wakes.update {
            self.auxiliary.drain_update_results();
        }
        if wakes.media {
            change = self.auxiliary.drain_media(
                self.primary_dock.window(),
                self.dock_model,
                self.graphics,
            )?;
        }
        if wakes.search_catalog {
            let catalog = self.auxiliary.publish_catalog(
                self.primary_dock.window(),
                self.dock_model,
                self.window_tracker,
                self.graphics,
            )?;
            change = change.max(catalog);
        }
        if wakes.icon_hydration {
            let started = std::time::Instant::now();
            let hydration = self.auxiliary.drain_hydrated_icons(self.dock_model);
            let elapsed = started.elapsed();
            timing.record(
                lotus_windows::responsiveness::UiMessagePhase::Asset,
                elapsed,
            );
            specialized = specialized.saturating_add(elapsed);
            change = change.max(hydration);
        }

        if self.dock_model.scene().desired_size() != previous_size {
            self.primary_dock
                .resize_for_model(self.graphics, self.dock_model)?;
            change = PresentationChange::Dock;
        }
        if change == PresentationChange::Dock {
            self.primary_dock.invalidate();
        }

        timing.record(
            lotus_windows::responsiveness::UiMessagePhase::Wake,
            wake_started.elapsed().saturating_sub(specialized),
        );
        Ok(change != PresentationChange::None)
    }

    pub(super) fn handle_input_wake(&mut self) -> bool {
        self.auxiliary
            .handle_input_actions(
                self.primary_dock.window(),
                self.window_tracker,
                self.dock_model,
                self.graphics,
            )
            .requests_frame()
    }
}

pub(super) use lotus_windows::input::is_input_wake;
