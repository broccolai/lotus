use lotus_windows::icon_hydrator::is_icon_hydration_wake;
use lotus_windows::media::is_media_wake;
use lotus_windows::search_catalog::is_search_catalog_wake;
use lotus_windows::update::is_update_wake;

use super::MessageLoop;
use super::timing::MessageTiming;
use crate::app::runtime::present_dock_change;
use crate::app::{AppError, RuntimeServices};

#[derive(Clone, Copy)]
pub(super) struct WakeEvents {
    search_catalog: bool,
    update: bool,
    media: bool,
    badges: bool,
    icon_hydration: bool,
}

impl WakeEvents {
    pub(super) const fn any(self) -> bool {
        self.search_catalog
            || self.update
            || self.media
            || self.badges
            || self.icon_hydration
    }

    pub(super) fn from_message(runtime: &RuntimeServices<'_>, message: u32) -> Self {
        Self {
            search_catalog: is_search_catalog_wake(message),
            update: is_update_wake(message),
            media: is_media_wake(message),
            badges: runtime.badges.is_wake(message),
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
        let mut changed = false;
        let mut presented_size = self.dock_model.scene().desired_size();
        if wakes.update {
            self.auxiliary.drain_update_results();
        }
        if wakes.badges
            && let Some(snapshot) = self.runtime.badges.snapshot()
        {
            self.dock_model.set_notifications(snapshot);
            self.render_dock();
            changed = true;
        }
        if wakes.media && self.auxiliary.drain_media(self.dock_model) {
            present_dock_change(
                self.primary_dock,
                self.graphics,
                self.auxiliary,
                self.dock_model,
            )?;
            presented_size = self.dock_model.scene().desired_size();
            self.render_dock();
            changed = true;
        }
        if wakes.search_catalog {
            let catalog = self.auxiliary.publish_catalog(
                self.primary_dock.window(),
                self.dock_model,
                self.window_tracker,
                self.graphics,
            )?;
            if catalog.dock_presentation_changed() {
                present_dock_change(
                    self.primary_dock,
                    self.graphics,
                    self.auxiliary,
                    self.dock_model,
                )?;
                presented_size = self.dock_model.scene().desired_size();
            }
            changed |= catalog.requests_frame();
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
            if hydration.dock_presentation_changed() {
                self.render_dock();
            }
            changed |= hydration.requests_frame();
        }

        if self.dock_model.scene().desired_size() != presented_size {
            present_dock_change(
                self.primary_dock,
                self.graphics,
                self.auxiliary,
                self.dock_model,
            )?;
            changed = true;
        }

        timing.record(
            lotus_windows::responsiveness::UiMessagePhase::Wake,
            wake_started.elapsed().saturating_sub(specialized),
        );
        Ok(changed)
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

    fn render_dock(&mut self) {
        self.primary_dock.invalidate();
    }
}

pub(super) use lotus_windows::input::is_input_wake;
