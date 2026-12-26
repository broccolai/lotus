use iced::Element;
use lotus_framework_ui::controls::Button;
use lotus_framework_ui::icons::Icon;
use lotus_framework_ui::popup::{self, Confirmation};
use lotus_framework_ui::settings;
use lotus_framework_ui::status::{self, Kind};
use lotus_settings_protocol::{DesktopMode, SupportAction, SupportOutcome};

use super::workspace::{fixed_strip, section};

const RESET: &str = "lotus-support-reset";

#[derive(Clone, Copy, Debug)]
pub(super) enum Event {
    Run(SupportAction),
    Confirm,
    Cancel,
}

#[derive(Default)]
pub(super) struct State {
    mode: DesktopMode,
    welcome_repair: bool,
    restart_required: bool,
    confirmation: Option<SupportAction>,
    feedback: Option<(Kind, &'static str)>,
}

impl State {
    pub(super) fn new(mode: DesktopMode, welcome_repair: bool) -> Self {
        Self {
            mode,
            welcome_repair,
            ..Self::default()
        }
    }

    pub(super) const fn restart_required(&self) -> bool {
        self.restart_required
    }

    pub(super) const fn confirming(&self) -> bool {
        self.confirmation.is_some()
    }

    pub(super) fn cancel(&mut self) {
        self.confirmation = None;
    }

    pub(super) fn action(&mut self, event: Event, unsaved: bool) -> Option<SupportAction> {
        use SupportAction::{FinishReset, Reset, RestartLotus};

        let action = match event {
            Event::Run(_) if self.confirmation.is_some() => return None,
            Event::Run(FinishReset) if !self.restart_required => return None,
            Event::Run(action) if self.restart_required && action != FinishReset => {
                return None;
            }
            Event::Run(RestartLotus) if self.mode != DesktopMode::Shell => {
                return None;
            }

            Event::Run(RestartLotus) if unsaved => {
                self.feedback =
                    Some((Kind::Attention, "Apply or revert your changes first."));
                return None;
            }
            Event::Run(Reset) => {
                self.confirmation = Some(Reset);
                return None;
            }
            Event::Run(action) => action,
            Event::Confirm => self.confirmation.take()?,
            Event::Cancel => {
                self.cancel();
                return None;
            }
        };
        self.feedback = None;
        Some(action)
    }

    pub(super) fn receive(
        &mut self,
        action: Option<SupportAction>,
        outcome: SupportOutcome,
    ) {
        self.restart_required |= matches!(
            outcome,
            SupportOutcome::RestartRequired | SupportOutcome::Restarting
        );
        self.feedback = match outcome {
            SupportOutcome::Canceled => None,
            SupportOutcome::WelcomeRepaired => {
                self.welcome_repair = false;
                Some((Kind::Success, "Ready for your next sign-in."))
            }
            SupportOutcome::Exported => Some((
                Kind::Success,
                match action {
                    Some(SupportAction::ExportDiagnostics) => "Diagnostic report saved.",
                    _ => "Settings backup saved.",
                },
            )),
            SupportOutcome::Unavailable => Some((
                Kind::Attention,
                "This action is unavailable in this session.",
            )),
            SupportOutcome::BringToFront => Some((
                Kind::Attention,
                "Bring Lotus Settings to the front and try again.",
            )),
            SupportOutcome::Busy => Some((
                Kind::Attention,
                "Lotus is saving another change. Try again shortly.",
            )),
            SupportOutcome::Failed => Some((Kind::Attention, failure_message(action))),
            SupportOutcome::Restarting => Some((Kind::Waiting, "Restarting Lotus…")),
            SupportOutcome::RestartRequired => Some((
                Kind::Attention,
                "The reset is saved. Restart Lotus to finish.",
            )),
        };
    }

    pub(super) fn view(
        &self,
        pending: Option<SupportAction>,
        interactive: bool,
    ) -> Element<'_, Event> {
        let enabled = interactive && pending.is_none();
        let sections = if self.restart_required {
            vec![section(
                "Recovery",
                [action_row(
                    "Finish resetting Lotus",
                    "Restart",
                    SupportAction::FinishReset,
                    enabled,
                )],
            )]
        } else {
            vec![
                section(
                    "Exports",
                    [
                        action_row(
                            "Settings backup",
                            "Export…",
                            SupportAction::ExportSettings,
                            enabled,
                        ),
                        action_row(
                            "Diagnostic report",
                            "Export…",
                            SupportAction::ExportDiagnostics,
                            enabled,
                        ),
                    ],
                ),
                section("Recovery", {
                    let mut rows = Vec::new();
                    if self.welcome_repair {
                        rows.push(action_row(
                            "Wallpaper at sign-in",
                            "Repair",
                            SupportAction::RepairWelcome,
                            enabled,
                        ));
                    }
                    if self.mode == DesktopMode::Shell {
                        rows.push(action_row(
                            "Lotus",
                            "Restart",
                            SupportAction::RestartLotus,
                            enabled,
                        ));
                    }
                    rows.push(action_row(
                        "Lotus settings",
                        "Reset…",
                        SupportAction::Reset,
                        enabled,
                    ));
                    rows
                }),
            ]
        };
        let feedback = self
            .feedback
            .or_else(|| pending.map(|action| (Kind::Waiting, pending_message(action))));
        let tools = settings::preferences(sections);
        let feedback = feedback
            .map(|(kind, text)| fixed_strip(status::Notice::new(kind, text).view()));
        iced::widget::column![tools]
            .extend(feedback)
            .spacing(12)
            .into()
    }

    pub(super) fn panel<M: Clone + 'static>(
        &self,
        message: impl Fn(Event) -> M,
    ) -> Option<popup::Panel<'static, M>> {
        let (anchor, copy) = match self.confirmation? {
            SupportAction::Reset => (
                RESET,
                Confirmation {
                    title: "Reset Lotus?",
                    detail: "Lotus backs up your saved settings, restores defaults, and restarts. Unsaved edits are discarded. Custom assets stay on this PC.",
                    action: "Reset and restart",
                },
            ),
            _ => return None,
        };
        Some(popup::confirmation(
            anchor,
            copy,
            message(Event::Cancel),
            message(Event::Confirm),
        ))
    }
}

fn action_row(
    label: &str,
    button: &str,
    action: SupportAction,
    enabled: bool,
) -> Element<'static, Event> {
    let icon = match action {
        SupportAction::ExportSettings => Icon::Settings,
        SupportAction::ExportDiagnostics => Icon::Database,
        SupportAction::RepairWelcome => Icon::Monitor,
        SupportAction::RestartLotus | SupportAction::FinishReset => Icon::Refresh,
        SupportAction::Reset => Icon::Return,
    };
    let message = Event::Run(action);
    let message = enabled.then_some(message);
    let action = match action {
        SupportAction::Reset => popup::dialog_trigger(RESET, button, message),
        _ => Button::new(button, message).view(),
    };
    settings::preference_line(icon, label, action)
}

const fn pending_message(action: SupportAction) -> &'static str {
    match action {
        SupportAction::ExportSettings | SupportAction::ExportDiagnostics => {
            "Preparing export…"
        }
        SupportAction::RepairWelcome => "Waiting for Windows approval…",
        SupportAction::Reset => "Backing up and resetting Lotus…",
        SupportAction::RestartLotus | SupportAction::FinishReset => "Restarting Lotus…",
    }
}

const fn failure_message(action: Option<SupportAction>) -> &'static str {
    match action {
        Some(SupportAction::RepairWelcome) => {
            "Could not repair sign-in. Approve with the same account."
        }
        Some(SupportAction::ExportSettings) => "Lotus could not export its settings.",
        Some(SupportAction::ExportDiagnostics) => {
            "Lotus could not save a diagnostic report."
        }
        Some(SupportAction::RestartLotus) => "Lotus could not restart.",
        Some(SupportAction::Reset) => "Lotus could not reset its settings.",
        _ => "Lotus could not finish this action.",
    }
}
