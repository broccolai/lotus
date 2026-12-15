use iced::Element;
use lotus_framework_ui::controls::Button;
use lotus_framework_ui::popup::{self, Confirmation};
use lotus_framework_ui::settings;
use lotus_framework_ui::status::{self, Kind};
use lotus_settings_protocol::{DesktopMode, SupportAction, SupportOutcome};

const SETUP: &str = "lotus-support-setup";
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
    restart_required: bool,
    confirmation: Option<SupportAction>,
    feedback: Option<(Kind, &'static str)>,
}

impl State {
    pub(super) fn new(mode: DesktopMode) -> Self {
        Self {
            mode,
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

    pub(super) fn action(&mut self, event: Event, dirty: bool) -> Option<SupportAction> {
        use SupportAction::{FinishReset, OpenSetup, Reset, RestartIntegration};

        let action = match event {
            Event::Run(_) if self.confirmation.is_some() => return None,
            Event::Run(FinishReset) if !self.restart_required => return None,
            Event::Run(action) if self.restart_required && action != FinishReset => {
                return None;
            }
            Event::Run(RestartIntegration) if self.mode != DesktopMode::Explorer => {
                return None;
            }
            Event::Run(OpenSetup) if self.mode == DesktopMode::Standalone => return None,
            Event::Run(Reset) => {
                self.confirmation = Some(Reset);
                return None;
            }
            Event::Run(OpenSetup) if dirty => {
                self.confirmation = Some(OpenSetup);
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
            SupportOutcome::Exported => Some((
                Kind::Success,
                match action {
                    Some(SupportAction::ExportDiagnostics) => "Debug snapshot saved.",
                    _ => "Settings backup saved.",
                },
            )),
            SupportOutcome::Recovered => {
                Some((Kind::Success, "Windows integration restarted."))
            }
            SupportOutcome::Degraded => Some((
                Kind::Attention,
                "Lotus restarted integration, but some parts still need attention.",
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
        let mut sections = if self.restart_required {
            vec![settings::section(
                "Recovery",
                [action_row(
                    "Finish resetting Lotus",
                    "Your previous settings are backed up.",
                    "Restart Lotus",
                    SupportAction::FinishReset,
                    enabled,
                )],
            )]
        } else {
            vec![
                settings::section(
                    "Exports",
                    [
                        action_row(
                            "Settings backup",
                            "Save a copy of your applied settings.",
                            "Export settings…",
                            SupportAction::ExportSettings,
                            enabled,
                        ),
                        action_row(
                            "Debug snapshot",
                            "Save a report about Lotus and its Windows integration.",
                            "Export snapshot…",
                            SupportAction::ExportDiagnostics,
                            enabled,
                        ),
                    ],
                ),
                settings::section("Recovery", {
                    let mut rows = Vec::new();
                    if self.mode != DesktopMode::Standalone {
                        rows.extend([
                            action_row(
                                "Windows integration",
                                if self.mode == DesktopMode::Explorer {
                                    "Reconnect the dock, tray and shell integration."
                                } else {
                                    "Available when Windows integration is enabled."
                                },
                                "Restart integration",
                                SupportAction::RestartIntegration,
                                enabled && self.mode == DesktopMode::Explorer,
                            ),
                            action_row(
                                "First setup",
                                "Review which Lotus features are enabled.",
                                "Run setup…",
                                SupportAction::OpenSetup,
                                enabled,
                            ),
                        ]);
                    }
                    rows.push(action_row(
                        "Reset Lotus",
                        "Back up settings and restore the defaults.",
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
        if let Some((kind, text)) = feedback {
            sections.push(status::Notice::new(kind, text).view());
        }
        settings::page(iced::widget::container(settings::groups(sections)).padding([0, 16]))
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
            SupportAction::OpenSetup => (
                SETUP,
                Confirmation {
                    title: "Discard changes and open setup?",
                    detail: "Your unsaved settings edits will be discarded.",
                    action: "Discard and open",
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
    detail: &str,
    button: &str,
    action: SupportAction,
    enabled: bool,
) -> Element<'static, Event> {
    let message = Event::Run(action);
    let message = enabled.then_some(message);
    let action = match action {
        SupportAction::Reset => popup::dialog_trigger(RESET, button, message),
        SupportAction::OpenSetup => popup::dialog_trigger(SETUP, button, message),
        _ => Button::new(button, message).view(),
    };
    settings::action_row(label, detail, action)
}

const fn pending_message(action: SupportAction) -> &'static str {
    match action {
        SupportAction::ExportSettings | SupportAction::ExportDiagnostics => {
            "Preparing export…"
        }
        SupportAction::RestartIntegration => "Restarting Windows integration…",
        SupportAction::OpenSetup => "Opening first setup…",
        SupportAction::Reset => "Backing up and resetting Lotus…",
        SupportAction::FinishReset => "Restarting Lotus…",
    }
}

const fn failure_message(action: Option<SupportAction>) -> &'static str {
    match action {
        Some(SupportAction::ExportSettings) => "Lotus could not export its settings.",
        Some(SupportAction::ExportDiagnostics) => "Lotus could not save a debug snapshot.",
        Some(SupportAction::OpenSetup) => "Lotus could not open first setup.",
        Some(SupportAction::Reset) => "Lotus could not reset its settings.",
        _ => "Lotus could not finish this action.",
    }
}
