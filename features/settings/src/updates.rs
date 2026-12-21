use iced::widget::{Space, column, container, row};
use iced::{Center, Element};
use lotus_framework_ui::controls::{ActionHeight, ActionWidth, Button};
use lotus_framework_ui::icons::{GlyphSize, GlyphTone, Icon};
use lotus_framework_ui::{theme, updates};
use lotus_settings_protocol::{
    UpdateAction, UpdateIssue, UpdateOutcome, UpdateSchedule, UpdateState,
};

use super::Message;

const SHELL_PENDING: &str = "shell at next sign-in";

pub(super) enum Updates {
    Idle,
    Checking,
    Preparing {
        schedule: UpdateSchedule,
        progress: u8,
    },
    Result(UpdateOutcome),
    Failed(UpdateIssue),
}

impl Updates {
    pub(super) fn new(state: UpdateState) -> Option<Self> {
        Some(match state {
            UpdateState::Disabled => return None,
            UpdateState::Enabled => Self::Idle,
            UpdateState::Preparing { schedule, progress } => {
                Self::Preparing { schedule, progress }
            }
            UpdateState::Scheduled(schedule) => {
                Self::Result(UpdateOutcome::Scheduled(schedule))
            }
        })
    }

    pub(super) fn reset_offer(&mut self) {
        if !matches!(
            self,
            Self::Preparing { .. } | Self::Result(UpdateOutcome::Scheduled(_))
        ) {
            *self = Self::Idle;
        }
    }

    pub(super) const fn available(&self) -> bool {
        matches!(self, Self::Result(UpdateOutcome::Available { .. }))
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

    pub(super) fn action(
        &mut self,
        action: UpdateAction,
        has_changes: bool,
    ) -> Option<UpdateAction> {
        use UpdateAction::{Check, Install};
        *self = match (action, &*self) {
            (Check, state) if state.can_check() => Self::Checking,
            (Install, Self::Result(UpdateOutcome::Available { schedule }))
                if !has_changes =>
            {
                Self::Preparing {
                    schedule: *schedule,
                    progress: 0,
                }
            }
            _ => return None,
        };
        Some(action)
    }

    pub(super) fn progress(&mut self, value: u8) {
        if let Self::Preparing { progress, .. } = self {
            *progress = value;
        }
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

    pub(super) fn details(&self, has_changes: bool) -> Element<'static, Message> {
        match self {
            Self::Idle => check_button("check for updates"),
            Self::Checking => status(Icon::Refresh, "checking…"),
            Self::Failed(issue) => check_with_note("try again", issue_message(*issue)),
            Self::Result(UpdateOutcome::Current) => {
                check_with_note("check for updates", "up to date")
            }
            Self::Result(UpdateOutcome::Available { schedule }) => {
                if has_changes {
                    return theme::caption("apply or revert your changes first").into();
                }
                let action = Button::new("update", Message::Update(UpdateAction::Install))
                    .icon(Icon::Import)
                    .primary()
                    .width(ActionWidth::Fill)
                    .height(ActionHeight::Large)
                    .view();
                offer(action, *schedule)
            }
            Self::Preparing { schedule, progress } => {
                let label = if *progress == 100 {
                    "installing"
                } else {
                    "downloading"
                };
                offer(updates::progress(label, *progress), *schedule)
            }
            Self::Result(UpdateOutcome::Scheduled(schedule)) => {
                use UpdateSchedule::{
                    NextSignIn, RestartAndSignIn, RestartFailed, RestartRequested,
                    Settings, SettingsAndSignIn,
                };
                match schedule {
                    Settings => status(Icon::Check, "reopen settings to finish"),
                    SettingsAndSignIn => check_with_note(
                        "check for updates",
                        "reopen settings · shell at next sign-in",
                    ),
                    RestartRequested => status(Icon::Refresh, "restarting dock…"),
                    RestartAndSignIn => {
                        status(Icon::Refresh, "restarting dock · shell at next sign-in")
                    }
                    NextSignIn => check_with_note("check for updates", SHELL_PENDING),
                    RestartFailed => column![
                        check_button("check for updates"),
                        hint(
                            Icon::Warning,
                            "dock restart failed · sign in again to finish"
                        )
                    ]
                    .align_x(Center)
                    .spacing(12)
                    .into(),
                }
            }
        }
    }
}

fn check_button(label: &'static str) -> Element<'static, Message> {
    container(
        Button::new(label, Message::Update(UpdateAction::Check))
            .primary()
            .width(ActionWidth::Fill)
            .height(ActionHeight::Large)
            .view(),
    )
    .width(216)
    .into()
}

fn check_with_note(label: &'static str, note: &'static str) -> Element<'static, Message> {
    column![check_button(label), theme::caption(note)]
        .align_x(Center)
        .spacing(12)
        .into()
}

fn status(icon: Icon, label: &'static str) -> Element<'static, Message> {
    container(hint(icon, label)).center_y(44).into()
}

fn hint(icon: Icon, label: &'static str) -> Element<'static, Message> {
    row![
        icon.glyph_with(GlyphSize::Small, GlyphTone::Muted),
        theme::caption(label)
    ]
    .align_y(Center)
    .spacing(6)
    .into()
}

fn offer(
    action: Element<'static, Message>,
    schedule: UpdateSchedule,
) -> Element<'static, Message> {
    use UpdateSchedule::{
        NextSignIn, RestartAndSignIn, RestartFailed, RestartRequested, Settings,
        SettingsAndSignIn,
    };
    let first = match schedule {
        Settings | SettingsAndSignIn => hint(Icon::Settings, "settings on reopen"),
        RestartRequested | RestartAndSignIn => hint(Icon::Refresh, "dock restarts now"),
        NextSignIn | RestartFailed => hint(Icon::Monitor, SHELL_PENDING),
    };
    let mut timing = row![first].align_y(Center).spacing(12);
    if matches!(schedule, SettingsAndSignIn | RestartAndSignIn) {
        let divider =
            container(Space::new().width(1).height(14)).style(|theme: &iced::Theme| {
                container::Style::default()
                    .background(theme.palette().text.scale_alpha(0.20))
            });
        timing = timing
            .push(divider)
            .push(hint(Icon::Monitor, SHELL_PENDING));
    }
    column![container(action).width(216), timing]
        .align_x(Center)
        .spacing(12)
        .into()
}

fn issue_message(issue: UpdateIssue) -> &'static str {
    match issue {
        UpdateIssue::AlreadyScheduled => SHELL_PENDING,
        UpdateIssue::Busy => "update in progress",
        UpdateIssue::Unavailable => "updates require an installed copy of lotus",
        UpdateIssue::OfferExpired => "update expired · check again",
        UpdateIssue::CheckFailed => "couldn’t check for updates",
        UpdateIssue::DownloadFailed => "couldn’t download the update",
        UpdateIssue::InstallFailed => "couldn’t prepare the update",
    }
}

#[test]
fn only_a_confirmed_offer_changes_the_about_row() {
    let mut updates = Updates::Idle;
    for result in [Ok(UpdateOutcome::Current), Err(UpdateIssue::CheckFailed)] {
        assert!(updates.action(UpdateAction::Check, false).is_some());
        assert!(!updates.available());
        updates.receive(result);
        assert!(!updates.available());
    }
    assert!(updates.action(UpdateAction::Check, false).is_some());
    updates.receive(Ok(UpdateOutcome::Available {
        schedule: UpdateSchedule::NextSignIn,
    }));
    assert!(updates.available());
    assert!(updates.action(UpdateAction::Install, true).is_none());
    assert!(updates.action(UpdateAction::Install, false).is_some());
    assert!(!updates.available());
}
