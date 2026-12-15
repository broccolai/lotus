use lotus_core::settings::UpdateChannel;
use lotus_settings_protocol::UpdateAction;
use lotus_windows::startup::StartupMode;
use lotus_windows::update::{Release, UpdateChecker, UpdateResult, UpdateStartError};

use super::preview::SettingsPreview;
use super::preview_update::PreviewUpdates;

pub(super) struct SettingsUpdates {
    allowed: bool,
    checker: UpdateChecker,
    pending: Option<Release>,
    preview: PreviewUpdates,
}

impl SettingsUpdates {
    pub(super) fn new(updates_allowed: bool) -> Self {
        Self {
            allowed: updates_allowed,
            checker: UpdateChecker::new(updates_allowed),
            pending: None,
            preview: PreviewUpdates::default(),
        }
    }

    pub(super) const fn allowed(&self) -> bool {
        self.allowed
    }

    pub(super) fn offer(&mut self, release: Release) {
        self.pending = Some(release);
    }

    pub(super) fn take_offer(&mut self) -> Option<Release> {
        self.pending.take()
    }

    pub(super) fn pending_offer(&self) -> Option<&Release> {
        self.pending.as_ref()
    }

    pub(super) fn start_check(
        &mut self,
        channel: UpdateChannel,
    ) -> Result<bool, UpdateStartError> {
        self.checker.start_check(env!("CARGO_PKG_VERSION"), channel)
    }

    pub(super) fn start_download(
        &mut self,
        release: Release,
    ) -> Result<bool, UpdateStartError> {
        self.checker.start_download(release)
    }

    pub(super) fn preview_action(
        &mut self,
        preview: &SettingsPreview,
        action: UpdateAction,
        channel: UpdateChannel,
        mode: StartupMode,
    ) {
        self.preview
            .handle_action(&self.checker, preview, action, channel, mode);
    }

    pub(super) fn discard_preview_offer(&mut self) {
        self.preview.discard_offer();
    }

    pub(super) fn drain_results(&mut self, preview: &SettingsPreview) -> Vec<UpdateResult> {
        self.checker
            .drain()
            .filter_map(|result| self.preview.route_result(preview, result))
            .collect()
    }
}
