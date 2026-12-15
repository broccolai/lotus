use lotus_framework_ui::about::{Event, Update};
use lotus_framework_ui::updates::{
    Action, Completion, InstallNotice, Operation, Retry, Workflow,
};
use lotus_settings_protocol::{UpdateAction, UpdateIssue, UpdateOutcome};

#[derive(Default)]
pub(super) struct Updates {
    workflow: Workflow<Release, Staged>,
    operation: Option<Operation>,
    error: Option<&'static str>,
}

struct Release {
    version: String,
    notes: String,
}

struct Staged {
    version: String,
    installed: bool,
}

impl Updates {
    pub(super) fn action(
        &mut self,
        event: Event,
        has_changes: bool,
    ) -> Option<UpdateAction> {
        let Event::Update(action) = event else {
            return None;
        };
        if action == Action::Install && has_changes {
            return None;
        }
        self.operation = Some(self.workflow.begin(action)?.operation);
        self.error = None;
        Some(match action {
            Action::Check => UpdateAction::Check,
            Action::Download => UpdateAction::Download,
            Action::Install => UpdateAction::Install,
        })
    }

    pub(super) fn receive(
        &mut self,
        pending: UpdateAction,
        result: Result<UpdateOutcome, UpdateIssue>,
    ) -> bool {
        let (completion, error) = match result {
            Ok(UpdateOutcome::Current) => (Completion::Checked(None), None),
            Ok(UpdateOutcome::Available { version, notes }) => {
                (Completion::Checked(Some(Release { version, notes })), None)
            }
            Ok(UpdateOutcome::Ready { version, installed }) => {
                (Completion::Downloaded(Staged { version, installed }), None)
            }
            Ok(UpdateOutcome::Installing) => (Completion::InstallerStarted, None),
            Err(issue) => {
                let action = match pending {
                    UpdateAction::Check => Action::Check,
                    UpdateAction::Download => Action::Download,
                    UpdateAction::Install => Action::Install,
                };
                let retry = match issue {
                    UpdateIssue::Busy
                    | UpdateIssue::Unavailable
                    | UpdateIssue::DownloadFailed => Retry::SameAction,
                    UpdateIssue::OfferExpired
                    | UpdateIssue::CheckFailed
                    | UpdateIssue::InstallFailed => Retry::CheckAgain,
                };
                (
                    Completion::Failed(action, retry),
                    Some(issue_message(issue)),
                )
            }
        };
        let Some(operation) = self.operation.as_ref() else {
            return false;
        };
        if !self.workflow.finish(operation, completion) {
            return false;
        }
        self.operation = None;
        self.error = error;
        true
    }

    pub(super) fn view(&self, has_changes: bool) -> Update<'_> {
        let install = if has_changes {
            InstallNotice::Blocked("Apply or revert your settings before installing.")
        } else {
            InstallNotice::None
        };
        Update::from_workflow(
            &self.workflow,
            |release| (&release.version, &release.notes),
            |staged| (&staged.version, staged.installed),
            self.error,
        )
        .install_notice(install)
    }
}

fn issue_message(issue: UpdateIssue) -> &'static str {
    match issue {
        UpdateIssue::Busy => "Lotus is already working on an update. Try again shortly.",
        UpdateIssue::Unavailable => "Updates are unavailable in this session.",
        UpdateIssue::OfferExpired => {
            "Check again to get the latest update for this channel."
        }
        UpdateIssue::CheckFailed => "Lotus could not check for updates. Try again.",
        UpdateIssue::DownloadFailed => "Lotus could not prepare the update. Try again.",
        UpdateIssue::InstallFailed => "Lotus could not start the installer. Check again.",
    }
}
