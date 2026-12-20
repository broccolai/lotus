use iced::widget::column;
use iced::{Center, Element};
use lotus_framework_ui::controls::Button;
use lotus_framework_ui::theme;
use lotus_framework_ui::updates::{self, Action, Phase, View};
use lotus_settings_protocol::{
    UpdateAction, UpdateIssue, UpdateOutcome, UpdateSchedule, UpdateState,
};

use super::{Message, Page};

pub(super) enum Updates {
    Idle,
    Checking,
    Preparing,
    Result(UpdateOutcome),
    Failed(UpdateIssue),
}

impl Updates {
    pub(super) fn new(state: UpdateState) -> Option<Self> {
        Some(match state {
            UpdateState::Disabled => return None,
            UpdateState::Enabled => Self::Idle,
            UpdateState::Preparing => Self::Preparing,
            UpdateState::Scheduled(schedule) => {
                Self::Result(UpdateOutcome::Scheduled(schedule))
            }
        })
    }

    pub(super) fn reset_offer(&mut self) {
        if !matches!(
            self,
            Self::Preparing | Self::Result(UpdateOutcome::Scheduled(_))
        ) {
            *self = Self::Idle;
        }
    }

    pub(super) const fn idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    const fn can_check(&self) -> bool {
        matches!(
            self,
            Self::Idle
                | Self::Failed(_)
                | Self::Result(
                    UpdateOutcome::Current
                        | UpdateOutcome::Scheduled(
                            UpdateSchedule::NextSignIn
                                | UpdateSchedule::SettingsAndSignIn
                                | UpdateSchedule::RestartFailed
                        )
                )
        )
    }

    pub(super) const fn sidebar(&self) -> (&'static str, Message) {
        let about = Message::Page(Page::About);
        if self.can_check() {
            return ("Check for updates", Message::CheckUpdates);
        }
        match self {
            Self::Checking => ("Checking…", about),
            Self::Preparing => ("Preparing…", about),
            Self::Result(UpdateOutcome::Scheduled(UpdateSchedule::Settings)) => {
                ("Updated", about)
            }
            Self::Result(UpdateOutcome::Scheduled(_)) => ("Updating…", about),
            _ => ("View update", about),
        }
    }

    pub(super) fn action(
        &mut self,
        action: UpdateAction,
        has_changes: bool,
    ) -> Option<UpdateAction> {
        use UpdateAction::{Check, Install};
        *self = match (action, &*self) {
            (Check, state) if state.can_check() => Self::Checking,
            (Install, Self::Result(UpdateOutcome::Available { .. })) if !has_changes => {
                Self::Preparing
            }
            _ => return None,
        };
        Some(action)
    }

    pub(super) fn receive(&mut self, result: Result<UpdateOutcome, UpdateIssue>) {
        *self = match result {
            Ok(outcome) => Self::Result(outcome),
            Err(UpdateIssue::AlreadyScheduled) => {
                Self::Result(UpdateOutcome::Scheduled(UpdateSchedule::NextSignIn))
            }
            Err(issue) => Self::Failed(issue),
        };
    }

    pub(super) fn details(&self, has_changes: bool) -> Option<Element<'static, Message>> {
        let view = match self {
            Self::Idle => return None,
            Self::Checking => View::new(Phase::Checking, None),
            Self::Preparing => return Some(theme::caption("Updating…").into()),
            Self::Failed(issue) => View::new(Phase::Idle, Some(issue_message(*issue))),
            Self::Result(UpdateOutcome::Current) => View::new(Phase::Current, None),
            Self::Result(UpdateOutcome::Available {
                version,
                notes,
                schedule,
            }) => {
                let mut body = column![theme::body(format!("Lotus {version}"))]
                    .align_x(Center)
                    .spacing(8);
                if !notes.trim().is_empty() {
                    body = body.push(theme::caption(notes.clone()));
                }
                if has_changes {
                    body = body.push(theme::caption("Apply or revert your changes first."));
                } else {
                    let hint = match schedule {
                        UpdateSchedule::Settings => "Reopen Settings to see changes.",
                        UpdateSchedule::SettingsAndSignIn => {
                            "Settings on reopen. The rest at next sign-in."
                        }
                        UpdateSchedule::RestartRequested => {
                            "The dock will briefly restart."
                        }
                        UpdateSchedule::RestartAndSignIn => {
                            "Dock restarts now. The rest at next sign-in."
                        }
                        UpdateSchedule::NextSignIn | UpdateSchedule::RestartFailed => {
                            "Applies at next sign-in."
                        }
                    };
                    body = body.push(theme::caption(hint)).push(
                        Button::new("Update", Message::Update(UpdateAction::Install))
                            .primary()
                            .view(),
                    );
                }
                return Some(body.into());
            }
            Self::Result(UpdateOutcome::Scheduled(schedule)) => {
                return Some(
                    theme::caption(match schedule {
                        UpdateSchedule::Settings => "Updated. Reopen Settings.",
                        UpdateSchedule::SettingsAndSignIn => {
                            "Reopen Settings. The rest is ready for next sign-in."
                        }
                        UpdateSchedule::RestartRequested => "Restarting dock…",
                        UpdateSchedule::RestartAndSignIn => {
                            "Restarting dock. The rest is ready for next sign-in."
                        }
                        UpdateSchedule::NextSignIn => "Ready for next sign-in.",
                        UpdateSchedule::RestartFailed => {
                            "Dock restart failed. Ready at next sign-in."
                        }
                    })
                    .into(),
                );
            }
        };
        Some(updates::section(view).map(|action| match action {
            Action::Check => Message::CheckUpdates,

            // Only the Update button starts installation.
            Action::Download | Action::Install => Message::Sent,
        }))
    }
}

fn issue_message(issue: UpdateIssue) -> &'static str {
    match issue {
        UpdateIssue::AlreadyScheduled => "Ready for next sign-in.",
        UpdateIssue::Busy => "An update is already in progress.",
        UpdateIssue::Unavailable => "Updates require an installed copy of Lotus.",
        UpdateIssue::OfferExpired => "Update expired. Check again.",
        UpdateIssue::CheckFailed => "Couldn’t check for updates.",
        UpdateIssue::DownloadFailed => "Couldn’t download the update.",
        UpdateIssue::InstallFailed => "Couldn’t prepare the update.",
    }
}
