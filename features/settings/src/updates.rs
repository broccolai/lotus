use iced::widget::{Space, column, container, row};
use iced::{Center, Element};
use lotus_framework_ui::controls::{ActionHeight, ActionWidth, Button};
use lotus_framework_ui::icons::{GlyphSize, GlyphTone, Icon};
use lotus_framework_ui::{theme, updates};
use lotus_settings_protocol::{
    UpdateAction, UpdateIssue, UpdateOutcome, UpdateSchedule, UpdateState,
};

use super::{Message, Page};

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

    pub(super) const fn highlight(&self) -> bool {
        matches!(
            self,
            Self::Preparing { .. } | Self::Result(UpdateOutcome::Available { .. })
        )
    }

    const fn can_check(&self) -> bool {
        matches!(
            self,
            Self::Idle
                | Self::Failed(_)
                | Self::Result(
                    UpdateOutcome::Current
                        | UpdateOutcome::Available { .. }
                        | UpdateOutcome::Scheduled(
                            UpdateSchedule::NextSignIn
                                | UpdateSchedule::SettingsAndSignIn
                                | UpdateSchedule::RestartFailed
                        )
                )
        )
    }

    pub(super) fn sidebar(&self, page: Page) -> (&'static str, Option<Message>) {
        let about = (page != Page::About).then_some(Message::Page(Page::About));
        match self {
            Self::Result(UpdateOutcome::Available { .. }) if about.is_some() => {
                ("View update", about)
            }
            Self::Failed(_) if page == Page::About => {
                ("Try again", Some(Message::CheckUpdates))
            }
            _ if self.can_check() => ("Check for updates", Some(Message::CheckUpdates)),
            Self::Checking => ("Checking…", None),
            Self::Result(UpdateOutcome::Scheduled(UpdateSchedule::Settings)) => {
                ("Updated", about)
            }
            _ => ("Updating…", about),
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

    pub(super) fn details(&self, has_changes: bool) -> Option<Element<'static, Message>> {
        let panel = match self {
            Self::Idle | Self::Checking => return None,
            Self::Failed(issue) => status(Icon::Warning, issue_message(*issue)),
            Self::Result(UpdateOutcome::Current) => status(Icon::Check, "Up to date"),
            Self::Result(UpdateOutcome::Available { schedule }) => {
                if has_changes {
                    return Some(
                        theme::caption("Apply or revert your changes first.").into(),
                    );
                }
                let action = Button::new("Update", Message::Update(UpdateAction::Install))
                    .icon(Icon::Import)
                    .primary()
                    .width(ActionWidth::Fill)
                    .height(ActionHeight::Large)
                    .view();
                offer(action, *schedule)
            }
            Self::Preparing { schedule, progress } => {
                let label = if *progress == 100 {
                    "Installing"
                } else {
                    "Downloading"
                };
                offer(updates::progress(label, *progress), *schedule)
            }
            Self::Result(UpdateOutcome::Scheduled(schedule)) => {
                use UpdateSchedule::{
                    NextSignIn, RestartAndSignIn, RestartFailed, RestartRequested,
                    Settings, SettingsAndSignIn,
                };
                match schedule {
                    Settings => status(Icon::Check, "Reopen Settings to finish"),
                    SettingsAndSignIn => {
                        status(Icon::Check, "Reopen Settings · Desktop at next sign-in")
                    }
                    RestartRequested => status(Icon::Refresh, "Restarting dock…"),
                    RestartAndSignIn => {
                        status(Icon::Refresh, "Restarting dock · Desktop at next sign-in")
                    }
                    NextSignIn => status(Icon::Check, "Ready for next sign-in"),
                    RestartFailed => {
                        status(Icon::Warning, "Dock restart failed. Ready at next sign-in.")
                    }
                }
            }
        };
        Some(panel)
    }
}

fn status(icon: Icon, label: &'static str) -> Element<'static, Message> {
    container(
        row![icon.glyph(), theme::body(label)]
            .spacing(8)
            .align_y(Center),
    )
    .center_y(44)
    .into()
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
    let desktop = hint(Icon::Monitor, "Desktop at next sign-in");
    let first = match schedule {
        Settings | SettingsAndSignIn => hint(Icon::Settings, "Settings on reopen"),
        RestartRequested | RestartAndSignIn => hint(Icon::Refresh, "Dock restarts now"),
        NextSignIn | RestartFailed => hint(Icon::Monitor, "At next sign-in"),
    };
    let mut timing = row![first].align_y(Center).spacing(12);
    if matches!(schedule, SettingsAndSignIn | RestartAndSignIn) {
        let divider =
            container(Space::new().width(1).height(14)).style(|theme: &iced::Theme| {
                container::Style::default()
                    .background(theme.palette().text.scale_alpha(0.20))
            });
        timing = timing.push(divider).push(desktop);
    }
    column![container(action).width(216), timing]
        .align_x(Center)
        .spacing(12)
        .into()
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

#[test]
fn about_keeps_a_working_update_action_after_checking() {
    let mut updates = Updates::Idle;
    assert!(updates.action(UpdateAction::Check, false).is_some());
    assert!(updates.sidebar(Page::About).1.is_none());
    for result in [
        Ok(UpdateOutcome::Current),
        Ok(UpdateOutcome::Available {
            schedule: UpdateSchedule::NextSignIn,
        }),
        Err(UpdateIssue::CheckFailed),
    ] {
        updates.receive(result);
        let (label, action) = updates.sidebar(Page::About);
        assert_ne!(label, "");
        assert!(matches!(action, Some(Message::CheckUpdates)));
        assert!(updates.action(UpdateAction::Check, false).is_some());
    }
}
