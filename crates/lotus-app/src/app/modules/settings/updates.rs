use std::sync::mpsc::{self, Receiver, TryRecvError};

use lotus_core::settings::UpdateChannel;
use lotus_settings_protocol::{
    Reply, UpdateAction, UpdateIssue, UpdateOutcome, UpdateSchedule, UpdateState,
};
use lotus_windows::desktop::host::Supervisor;
use lotus_windows::diagnostics::record_error;
use lotus_windows::startup::StartupMode;
use lotus_windows::update::{
    InstallTiming, Release, StagedUpdate, UpdateChecker, UpdateResult, UpdateStartError,
    UpdateStatus, is_installed, start_install,
};

use super::window::SettingsWindow;

pub(super) struct SettingsUpdates {
    state: UpdateState,
    installer: Option<Receiver<Result<UpdateSchedule, UpdateIssue>>>,
    checker: UpdateChecker,
    job: Option<UpdateJob>,
    offer: Option<Offer>,
}

impl SettingsUpdates {
    pub(super) fn new(updates_allowed: bool) -> Self {
        Self {
            state: if updates_allowed && lotus_windows::update::pending_sign_in() {
                UpdateState::Scheduled(UpdateSchedule::NextSignIn)
            } else if updates_allowed {
                UpdateState::Enabled
            } else {
                UpdateState::Disabled
            },
            installer: None,
            checker: UpdateChecker::new(updates_allowed),
            job: None,
            offer: None,
        }
    }

    pub(super) const fn state(&self) -> UpdateState {
        self.state
    }
}

#[derive(Clone, Copy)]
struct UpdateJob {
    session: u64,
    channel: UpdateChannel,
}

struct Offer {
    source: UpdateJob,
    artifact: Artifact,
}

enum Artifact {
    Release(Release),
    Staged(StagedUpdate, bool),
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
        }
    }

    fn run_action(
        &mut self,
        session: u64,
        channel: UpdateChannel,
        mode: StartupMode,
        action: UpdateAction,
    ) -> Result<(), UpdateIssue> {
        if !mode.allows_update_operations() || self.state == UpdateState::Disabled {
            return Err(UpdateIssue::Unavailable);
        }
        if self.job.is_some() || self.state != UpdateState::Enabled {
            return Err(UpdateIssue::Busy);
        }
        if action == UpdateAction::Check {
            if !is_installed().map_err(|error| {
                record_error("settings.update_identity", &error);
                UpdateIssue::CheckFailed
            })? {
                return Err(UpdateIssue::Unavailable);
            }
            start(
                self.checker.start_check(env!("CARGO_PKG_VERSION"), channel),
                UpdateIssue::CheckFailed,
            )?;
            self.discard_offer();
            self.job = Some(UpdateJob { session, channel });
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
            (
                UpdateAction::RestartDock | UpdateAction::NextSignIn,
                Artifact::Staged(staged, can_restart),
            ) => {
                let timing = match action {
                    UpdateAction::RestartDock if *can_restart => InstallTiming::RestartDock,
                    UpdateAction::NextSignIn => InstallTiming::NextSignIn,
                    _ => return Err(UpdateIssue::OfferExpired),
                };
                let staged = staged.clone();
                let wake = self.checker.wake();
                let (sender, receiver) = mpsc::channel();
                std::thread::Builder::new()
                    .name("lotus-update-install".into())
                    .spawn(move || {
                        let result = std::panic::catch_unwind(|| install(&staged, timing))
                            .unwrap_or(Err(UpdateIssue::InstallFailed));
                        let _ = sender.send(result);
                        wake();
                    })
                    .map_err(|error| {
                        record_error("settings.update_worker", &error);
                        UpdateIssue::InstallFailed
                    })?;
                self.installer = Some(receiver);
                self.state = UpdateState::Preparing;
                self.discard_offer();
            }
            _ => return Err(UpdateIssue::OfferExpired),
        }
        Ok(())
    }

    // The worker keeps its lease until drain, so at most one result has an owner.
    pub(super) fn drain_results(&mut self, window: &SettingsWindow) {
        // An accepted install belongs to the dock, even if Settings was reopened.
        if let Some(receiver) = &self.installer {
            let result = match receiver.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err(UpdateIssue::InstallFailed),
            };
            self.installer = None;
            self.state = result.map_or(UpdateState::Enabled, UpdateState::Scheduled);
            if let Some((_, replies)) = window.update_target() {
                let _ =
                    replies.try_send(Reply::Update(result.map(UpdateOutcome::Scheduled)));
            }
            return;
        }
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
                UpdateStatus::Current { .. } | UpdateStatus::Ahead { .. } => {
                    Ok(UpdateOutcome::Current)
                }
            },
            UpdateResult::Staged(Ok(staged)) => {
                let version = display_version(&staged.version);
                let Some(Offer {
                    artifact: Artifact::Release(release),
                    ..
                }) = self.offer.take()
                else {
                    return Err(UpdateIssue::OfferExpired);
                };
                let can_restart = release.timing == InstallTiming::RestartDock
                    && Supervisor::inherited().is_some_and(|host| host.is_attached());
                self.offer = Some(Offer {
                    source: job,
                    artifact: Artifact::Staged(staged, can_restart),
                });
                Ok(UpdateOutcome::Ready {
                    version,
                    can_restart,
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

fn install(
    staged: &StagedUpdate,
    timing: InstallTiming,
) -> Result<UpdateSchedule, UpdateIssue> {
    let supervisor = if timing == InstallTiming::RestartDock {
        Some(
            Supervisor::inherited()
                .filter(Supervisor::is_attached)
                .ok_or(UpdateIssue::InstallFailed)?,
        )
    } else {
        None
    };
    start_install(staged, timing).map_err(|error| {
        record_error("settings.update_install", &error);
        UpdateIssue::InstallFailed
    })?;
    let Some(supervisor) = supervisor else {
        return Ok(UpdateSchedule::NextSignIn);
    };
    match supervisor.request_restart() {
        Ok(()) => Ok(UpdateSchedule::RestartRequested),
        Err(error) => {
            record_error("settings.update_restart", &error);
            Ok(UpdateSchedule::RestartFailed)
        }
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
