use iced::widget::{column, row};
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

    pub(super) const fn sidebar(&self) -> (&'static str, Message) {
        let about = Message::Page(Page::About);
        match self {
            Self::Idle | Self::Result(UpdateOutcome::Current) | Self::Failed(_) => {
                ("Check for updates", Message::CheckUpdates)
            }
            Self::Checking => ("Checking…", about),
            Self::Preparing => ("Preparing…", about),
            Self::Result(UpdateOutcome::Scheduled(_)) => ("Update pending", about),
            Self::Result(_) => ("View update", about),
        }
    }

    pub(super) fn action(
        &mut self,
        action: UpdateAction,
        has_changes: bool,
    ) -> Option<UpdateAction> {
        use UpdateAction::{Check, NextSignIn, RestartDock};
        *self = match (action, &*self) {
            (
                Check,
                Self::Idle | Self::Result(UpdateOutcome::Current) | Self::Failed(_),
            ) => Self::Checking,
            (
                RestartDock | NextSignIn,
                Self::Result(UpdateOutcome::Available { can_restart, .. }),
            ) if !has_changes && (action == NextSignIn || *can_restart) => Self::Preparing,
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
                can_restart,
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
                    let later = Button::new(
                        "Update at next sign-in",
                        Message::Update(UpdateAction::NextSignIn),
                    );
                    if *can_restart {
                        let now = Button::new(
                            "Update & restart dock",
                            Message::Update(UpdateAction::RestartDock),
                        );
                        body =
                            body.push(row![now.primary().view(), later.view()].spacing(8));
                    } else {
                        body = body.push(later.primary().view());
                    }
                }
                return Some(body.into());
            }
            Self::Result(UpdateOutcome::Scheduled(schedule)) => {
                return Some(
                    theme::caption(match schedule {
                        UpdateSchedule::RestartRequested => "Dock restart requested.",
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

            // Only the explicit choices above can start an install.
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
