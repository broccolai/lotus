use std::sync::mpsc::{self, Receiver, TryRecvError};

use lotus_core::settings::UpdateChannel;
use lotus_settings_protocol::{
    Reply, UpdateAction, UpdateIssue, UpdateOutcome, UpdateSchedule, UpdateState,
};
use lotus_windows::desktop::host::Supervisor;
use lotus_windows::diagnostics::record_error;
use lotus_windows::update::{
    InstallTiming, Release, UpdateChecker, UpdateResult, UpdateStartError, UpdateStatus,
    is_installed, stage, start_install,
};

use super::window::SettingsWindow;
use crate::session::Session;

enum InstallEvent {
    Progress(u8),
    Finished(Result<UpdateSchedule, UpdateIssue>),
}

pub(super) struct SettingsUpdates {
    state: UpdateState,
    installer: Option<Receiver<InstallEvent>>,
    checker: UpdateChecker,
    job: Option<UpdateJob>,
    offer: Option<Offer>,
}

impl SettingsUpdates {
    pub(super) fn new(updates_allowed: bool) -> Self {
        Self {
            state: if updates_allowed {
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

    pub(super) fn state(&self) -> UpdateState {
        if self.state == UpdateState::Enabled && lotus_windows::update::pending_sign_in() {
            return UpdateState::Scheduled(UpdateSchedule::NextSignIn);
        }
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
    release: Release,
}

impl SettingsUpdates {
    pub(super) fn restart_blocked(&self) -> bool {
        self.job.is_some()
            || matches!(
                self.state,
                UpdateState::Preparing { .. } | UpdateState::Scheduled(_)
            )
    }

    pub(super) fn discard_offer(&mut self) {
        self.offer = None;
    }

    pub(super) fn handle_action(
        &mut self,
        window: &SettingsWindow,
        action: UpdateAction,
        channel: UpdateChannel,
        desktop: &Session,
    ) {
        let Some((session, replies)) = window.update_target() else {
            return;
        };
        if let Err(issue) = self.run_action(session, channel, desktop, action) {
            let _ = replies.try_send(Reply::Update(Err(issue)));
        }
    }

    fn run_action(
        &mut self,
        session: u64,
        channel: UpdateChannel,
        desktop: &Session,
        action: UpdateAction,
    ) -> Result<(), UpdateIssue> {
        if !desktop.mode().allows_update_operations() || self.state == UpdateState::Disabled
        {
            return Err(UpdateIssue::Unavailable);
        }
        if matches!(self.state, UpdateState::Scheduled(_)) {
            return Err(UpdateIssue::AlreadyScheduled);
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
                self.checker
                    .start_check(lotus_windows::update::installed_version(), channel),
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
        if !desktop.has_attached_supervisor() {
            return Err(UpdateIssue::Unavailable);
        }
        let release = offer.release.clone();
        let schedule = schedule(release.timing);
        let wake = self.checker.wake();
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("lotus-update-install".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(|| {
                    let mut last = std::time::Instant::now();
                    install(&release, |percent| {
                        if percent == 100 || last.elapsed().as_millis() >= 50 {
                            last = std::time::Instant::now();
                            let _ = sender.send(InstallEvent::Progress(percent));
                            wake();
                        }
                    })
                })
                .unwrap_or(Err(UpdateIssue::InstallFailed));
                let _ = sender.send(InstallEvent::Finished(result));
                wake();
            })
            .map_err(|error| {
                record_error("settings.update_worker", &error);
                UpdateIssue::InstallFailed
            })?;
        self.installer = Some(receiver);
        self.state = UpdateState::Preparing {
            schedule,
            progress: 0,
        };
        self.discard_offer();
        Ok(())
    }

    // The worker keeps its lease until drain, so at most one result has an owner.
    pub(super) fn drain_results(&mut self, window: &SettingsWindow, desktop: &Session) {
        // An accepted install belongs to the dock, even if Settings was reopened.
        if let Some(receiver) = &self.installer {
            let mut changed = false;
            let result = loop {
                match receiver.try_recv() {
                    Ok(InstallEvent::Finished(result)) => break result,
                    Ok(InstallEvent::Progress(value)) => {
                        if let UpdateState::Preparing { progress, .. } = &mut self.state {
                            *progress = value;
                            changed = true;
                        }
                    }
                    Err(TryRecvError::Empty) => {
                        if changed
                            && let UpdateState::Preparing { progress, .. } = self.state
                            && let Some((_, replies)) = window.update_target()
                        {
                            let _ = replies.try_send(Reply::UpdateProgress(progress));
                        }
                        return;
                    }
                    Err(TryRecvError::Disconnected) => {
                        break Err(UpdateIssue::InstallFailed);
                    }
                }
            };
            self.installer = None;
            self.state = match result {
                Ok(
                    plan @ (UpdateSchedule::RestartRequested
                    | UpdateSchedule::RestartAndSignIn),
                ) => UpdateState::Scheduled(plan),
                _ => UpdateState::Enabled,
            };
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
            let reply = self.finish(job, result, desktop);
            let _ = replies.try_send(Reply::Update(reply));
        }
    }

    fn finish(
        &mut self,
        job: UpdateJob,
        result: UpdateResult,
        desktop: &Session,
    ) -> Result<UpdateOutcome, UpdateIssue> {
        match result {
            Ok(status) => match status {
                UpdateStatus::Available { release, .. } => {
                    if !desktop.has_attached_supervisor() {
                        return Err(UpdateIssue::Unavailable);
                    }
                    Ok(self.offer_release(job, release))
                }
                UpdateStatus::Current { .. } | UpdateStatus::Ahead { .. } => {
                    if lotus_windows::update::pending_sign_in() {
                        Ok(UpdateOutcome::Scheduled(UpdateSchedule::NextSignIn))
                    } else {
                        Ok(UpdateOutcome::Current)
                    }
                }
            },
            Err(error) => {
                record_error("settings.update_check", &error);
                Err(UpdateIssue::CheckFailed)
            }
        }
    }

    fn offer_release(&mut self, source: UpdateJob, release: Release) -> UpdateOutcome {
        let schedule = schedule(release.timing);
        self.offer = Some(Offer { source, release });
        UpdateOutcome::Available { schedule }
    }
}

fn schedule(timing: InstallTiming) -> UpdateSchedule {
    match timing {
        InstallTiming::Settings => UpdateSchedule::Settings,
        InstallTiming::SettingsAndSignIn => UpdateSchedule::SettingsAndSignIn,
        InstallTiming::RestartDock => UpdateSchedule::RestartRequested,
        InstallTiming::RestartDockAndSignIn => UpdateSchedule::RestartAndSignIn,
        InstallTiming::NextSignIn => UpdateSchedule::NextSignIn,
    }
}

fn install(
    release: &Release,
    mut report: impl FnMut(u8),
) -> Result<UpdateSchedule, UpdateIssue> {
    let supervisor = Supervisor::inherited()
        .filter(Supervisor::active_sign_in)
        .ok_or(UpdateIssue::InstallFailed)?;
    let staged = stage(release, &mut report).map_err(|error| {
        record_error("settings.update_download", &error);
        UpdateIssue::DownloadFailed
    })?;
    report(100);
    start_install(&staged).map_err(|error| {
        record_error("settings.update_install", &error);
        UpdateIssue::InstallFailed
    })?;
    let plan = schedule(staged.timing);
    if staged.package.is_some()
        || !matches!(
            plan,
            UpdateSchedule::RestartRequested | UpdateSchedule::RestartAndSignIn
        )
    {
        return Ok(plan);
    }
    match supervisor.request_restart() {
        Ok(()) => Ok(plan),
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
