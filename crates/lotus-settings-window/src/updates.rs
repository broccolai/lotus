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
    Downloading,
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
            Self::Downloading => ("Downloading…", about),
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
        use UpdateAction::{Check, Download, NextSignIn, RestartDock};
        *self = match (action, &*self) {
            (
                Check,
                Self::Idle | Self::Result(UpdateOutcome::Current) | Self::Failed(_),
            ) => Self::Checking,
            (Download, Self::Result(UpdateOutcome::Available { .. })) => Self::Downloading,
            (
                RestartDock | NextSignIn,
                Self::Result(UpdateOutcome::Ready { can_restart, .. }),
            ) if !has_changes && (action == NextSignIn || *can_restart) => Self::Preparing,
            _ => return None,
        };
        Some(action)
    }

    pub(super) fn receive(&mut self, result: Result<UpdateOutcome, UpdateIssue>) {
        *self = match result {
            Ok(outcome) => Self::Result(outcome),
            Err(issue) => Self::Failed(issue),
        };
    }

    pub(super) fn details(&self, has_changes: bool) -> Option<Element<'static, Message>> {
        let view = match self {
            Self::Idle => return None,
            Self::Checking => View::new(Phase::Checking, None),
            Self::Downloading => View::new(Phase::Downloading, None),
            Self::Preparing => return Some(theme::caption("Preparing update…").into()),
            Self::Failed(issue) => View::new(Phase::Idle, Some(issue_message(*issue))),
            Self::Result(UpdateOutcome::Current) => View::new(Phase::Current, None),
            Self::Result(UpdateOutcome::Available { version, notes }) => {
                View::new(Phase::Available { version, notes }, None)
            }
            Self::Result(UpdateOutcome::Ready {
                version,
                can_restart,
            }) => {
                let mut body = column![theme::body(format!("Version {version} is ready"))]
                    .align_x(Center)
                    .spacing(8);
                if has_changes {
                    body = body.push(theme::caption("Apply or revert your changes first."));
                } else {
                    let later = Button::new(
                        "Next sign-in",
                        Message::Update(UpdateAction::NextSignIn),
                    );
                    if *can_restart {
                        let now = Button::new(
                            "Restart dock",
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
                        UpdateSchedule::NextSignIn => "Update pending until next sign-in.",
                        UpdateSchedule::RestartFailed => {
                            "Update prepared. Dock restart failed."
                        }
                    })
                    .into(),
                );
            }
        };
        Some(updates::section(view).map(|action| match action {
            Action::Check => Message::CheckUpdates,
            Action::Download => Message::Update(UpdateAction::Download),
            // Only the explicit choices above can start an install.
            Action::Install => Message::Sent,
        }))
    }
}

fn issue_message(issue: UpdateIssue) -> &'static str {
    match issue {
        UpdateIssue::Busy => "An update is already in progress.",
        UpdateIssue::Unavailable => "Updates require an installed copy of Lotus.",
        UpdateIssue::OfferExpired => "Update expired. Check again.",
        UpdateIssue::CheckFailed => "Couldn’t check for updates.",
        UpdateIssue::DownloadFailed => "Couldn’t download the update.",
        UpdateIssue::InstallFailed => "Couldn’t prepare the update.",
    }
}
