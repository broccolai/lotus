//! Check, download and install state. Applications execute work and own its payloads.

use std::sync::Arc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Check,
    Download,
    Install,
}

pub enum Work<'a, Release, Staged> {
    Check,
    Download(&'a Release),
    Install(&'a Staged),
}

/// Identifies one execution of an update action, including retries of that action.
#[derive(Clone, Debug)]
pub struct Operation {
    action: Action,
    identity: Arc<()>,
}

/// Work and the identity the host must carry back with its result.
pub struct Request<'a, Release, Staged> {
    pub operation: Operation,
    pub work: Work<'a, Release, Staged>,
}

pub enum Phase<'a, Release, Staged> {
    Idle,
    Checking,
    Current,
    Available(&'a Release),
    Downloading,
    Ready(&'a Staged),
    Installing,
}

pub enum Retry {
    SameAction,
    CheckAgain,
}

pub enum Completion<Release, Staged> {
    Checked(Option<Release>),
    Downloaded(Staged),
    InstallerStarted,
    Failed(Action, Retry),
}

impl<Release, Staged> Completion<Release, Staged> {
    const fn action(&self) -> Action {
        match self {
            Self::Checked(_) => Action::Check,
            Self::Downloaded(_) => Action::Download,
            Self::InstallerStarted => Action::Install,
            Self::Failed(action, _) => *action,
        }
    }
}

enum Status<Release, Staged> {
    Idle,
    Current,
    Available(Release),
    Ready(Staged),
    Installing,
}

/// One update operation at a time, with the current offer retained for a safe retry.
pub struct Workflow<Release, Staged> {
    status: Status<Release, Staged>,
    pending: Option<Operation>,
}

impl<Release, Staged> Default for Workflow<Release, Staged> {
    fn default() -> Self {
        Self {
            status: Status::Idle,
            pending: None,
        }
    }
}

impl<Release, Staged> Workflow<Release, Staged> {
    pub fn phase(&self) -> Phase<'_, Release, Staged> {
        match self.pending.as_ref().map(|operation| operation.action) {
            Some(Action::Check) => Phase::Checking,
            Some(Action::Download) => Phase::Downloading,
            Some(Action::Install) => Phase::Installing,
            None => match &self.status {
                Status::Idle => Phase::Idle,
                Status::Current => Phase::Current,
                Status::Available(release) => Phase::Available(release),
                Status::Ready(staged) => Phase::Ready(staged),
                Status::Installing => Phase::Installing,
            },
        }
    }

    /// Start the action offered in the current phase and return its inputs.
    pub fn begin(&mut self, action: Action) -> Option<Request<'_, Release, Staged>> {
        if self.pending.is_some() {
            return None;
        }
        let work = match (action, &self.status) {
            (Action::Check, Status::Idle | Status::Current | Status::Available(_)) => {
                Work::Check
            }
            (Action::Download, Status::Available(release)) => Work::Download(release),
            (Action::Install, Status::Ready(staged)) => Work::Install(staged),
            _ => return None,
        };
        let operation = Operation {
            action,
            identity: Arc::new(()),
        };
        self.pending = Some(operation.clone());
        Some(Request { operation, work })
    }

    /// Apply a result only for the exact operation that is still in progress.
    pub fn finish(
        &mut self,
        operation: &Operation,
        completion: Completion<Release, Staged>,
    ) -> bool {
        if operation.action != completion.action()
            || !self
                .pending
                .as_ref()
                .is_some_and(|pending| Arc::ptr_eq(&pending.identity, &operation.identity))
        {
            return false;
        }
        self.pending = None;
        self.status = match completion {
            Completion::Checked(Some(release)) => Status::Available(release),
            Completion::Checked(None) => Status::Current,
            Completion::Downloaded(staged) => Status::Ready(staged),
            Completion::InstallerStarted => Status::Installing,
            Completion::Failed(_, Retry::SameAction) => return true,
            Completion::Failed(_, Retry::CheckAgain) => Status::Idle,
        };
        true
    }
}
