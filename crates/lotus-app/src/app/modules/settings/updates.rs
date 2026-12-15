use lotus_core::settings::UpdateChannel;
use lotus_settings_protocol::{Reply, UpdateAction, UpdateIssue, UpdateOutcome};
use lotus_windows::diagnostics::record_error;
use lotus_windows::interaction::request_exit;
use lotus_windows::startup::StartupMode;
use lotus_windows::update::{
    Release, StagedUpdate, UpdateChecker, UpdateResult, UpdateStartError, UpdateStatus,
    is_installed, launch_installer,
};

use super::window::SettingsWindow;

pub(super) struct SettingsUpdates {
    allowed: bool,
    checker: UpdateChecker,
    job: Option<UpdateJob>,
    offer: Option<Offer>,
}

impl SettingsUpdates {
    pub(super) fn new(updates_allowed: bool) -> Self {
        Self {
            allowed: updates_allowed,
            checker: UpdateChecker::new(updates_allowed),
            job: None,
            offer: None,
        }
    }

    pub(super) const fn allowed(&self) -> bool {
        self.allowed
    }
}

#[derive(Clone, Copy)]
struct UpdateJob {
    session: u64,
    channel: UpdateChannel,
    installed: bool,
}

struct Offer {
    source: UpdateJob,
    artifact: Artifact,
}

enum Artifact {
    Release(Release),
    Staged(StagedUpdate),
}

impl SettingsUpdates {
    pub(super) fn discard_offer(&mut self) {
        self.offer = None;
    }

    pub(super) fn handle_action(
        &mut self,
        window: &SettingsWindow,
        action: UpdateAction,
        channel: UpdateChannel,
        mode: StartupMode,
    ) {
        let Some((session, replies)) = window.update_target() else {
            return;
        };
        if let Err(issue) = self.run_action(session, channel, mode, action) {
            let _ = replies.try_send(Reply::Update(Err(issue)));
        } else if action == UpdateAction::Install {
            let _ = replies.try_send(Reply::Update(Ok(UpdateOutcome::Installing)));
            request_exit(0);
        }
    }

    fn run_action(
        &mut self,
        session: u64,
        channel: UpdateChannel,
        mode: StartupMode,
        action: UpdateAction,
    ) -> Result<(), UpdateIssue> {
        if !mode.allows_update_operations() {
            return Err(UpdateIssue::Unavailable);
        }
        if self.job.is_some() {
            return Err(UpdateIssue::Busy);
        }
        if action == UpdateAction::Check {
            let installed = is_installed().map_err(|error| {
                record_error("settings.update_identity", &error);
                UpdateIssue::CheckFailed
            })?;
            start(
                self.checker.start_check(env!("CARGO_PKG_VERSION"), channel),
                UpdateIssue::CheckFailed,
            )?;
            self.discard_offer();
            self.job = Some(UpdateJob {
                session,
                channel,
                installed,
            });
            return Ok(());
        }
        let offer = self
            .offer
            .as_ref()
            .filter(|offer| {
                offer.source.session == session && offer.source.channel == channel
            })
            .ok_or(UpdateIssue::OfferExpired)?;
        match (action, &offer.artifact) {
            (UpdateAction::Download, Artifact::Release(release)) => {
                start(
                    self.checker.start_download(release.clone()),
                    UpdateIssue::DownloadFailed,
                )?;
                self.job = Some(offer.source);
            }
            (UpdateAction::Install, Artifact::Staged(staged)) => {
                let launched = launch_installer(staged, mode);
                self.discard_offer();
                launched.map_err(|error| {
                    record_error("settings.update_install", &error);
                    UpdateIssue::InstallFailed
                })?;
            }
            _ => return Err(UpdateIssue::OfferExpired),
        }
        Ok(())
    }

    // The worker keeps its lease until drain, so at most one result has an owner.
    pub(super) fn drain_results(&mut self, window: &SettingsWindow) {
        let result = self.checker.drain().last();
        if let Some(result) = result
            && let Some(job) = self.job.take()
            && let Some((session, replies)) = window.update_target()
            && session == job.session
        {
            let reply = self.finish(job, result);
            let _ = replies.try_send(Reply::Update(reply));
        }
    }

    fn finish(
        &mut self,
        job: UpdateJob,
        result: UpdateResult,
    ) -> Result<UpdateOutcome, UpdateIssue> {
        match result {
            UpdateResult::Checked(Ok(status)) => match status {
                UpdateStatus::Available { release, .. } => {
                    Ok(self.offer_release(job, release))
                }
                UpdateStatus::Current { release } if !job.installed => {
                    Ok(self.offer_release(job, release))
                }
                UpdateStatus::Current { .. } | UpdateStatus::Ahead { .. } => {
                    Ok(UpdateOutcome::Current)
                }
            },
            UpdateResult::Staged(Ok(staged)) => {
                let version = display_version(&staged.version);
                self.offer = Some(Offer {
                    source: job,
                    artifact: Artifact::Staged(staged),
                });
                Ok(UpdateOutcome::Ready {
                    version,
                    installed: job.installed,
                })
            }
            UpdateResult::Checked(Err(error)) => {
                record_error("settings.update_check", &error);
                Err(UpdateIssue::CheckFailed)
            }
            UpdateResult::Staged(Err(error)) => {
                record_error("settings.update_download", &error);
                Err(UpdateIssue::DownloadFailed)
            }
        }
    }

    fn offer_release(&mut self, source: UpdateJob, release: Release) -> UpdateOutcome {
        let version = display_version(&release.version);
        let notes = display_notes(&release.notes);
        self.offer = Some(Offer {
            source,
            artifact: Artifact::Release(release),
        });
        UpdateOutcome::Available { version, notes }
    }
}

fn start(
    result: Result<bool, UpdateStartError>,
    issue: UpdateIssue,
) -> Result<(), UpdateIssue> {
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err(UpdateIssue::Busy),
        Err(error) => {
            record_error("settings.update_start", &error);
            Err(issue)
        }
    }
}

fn display_version(version: &str) -> String {
    const DISPLAY_LIMIT: usize = 128;
    if version.len() <= DISPLAY_LIMIT {
        return version.into();
    }
    let end = version.floor_char_boundary(DISPLAY_LIMIT);
    format!("{}…", &version[..end])
}

fn display_notes(notes: &str) -> String {
    // JSON escapes can expand a byte sixfold inside the 48 KiB protocol frame.
    const DISPLAY_LIMIT: usize = 6 * 1024;
    if notes.len() <= DISPLAY_LIMIT {
        return notes.into();
    }
    let end = notes.floor_char_boundary(DISPLAY_LIMIT);
    format!("{}…", notes[..end].trim_end())
}
