use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::Duration;

use lotus_media::{MediaMailbox, MediaWorkerState};

use super::session::MediaWorker;
use super::{MediaCommand, MediaEvent, MediaSessionId};

pub(super) enum WorkerCommand {
    Wake,
    Execute {
        state: MediaWorkerState,
        session: MediaSessionId,
        command: MediaCommand,
    },
}

pub(super) fn run_worker(
    signal: &crate::window::interaction::WorkerSignal,
    commands: &Receiver<WorkerCommand>,
    callback_sender: &SyncSender<WorkerCommand>,
    mailbox: &Arc<MediaMailbox>,
) {
    let _completion = WorkerCompletion(Arc::clone(mailbox));
    let refresh_pending = Arc::new(AtomicBool::default());
    let mut reconcile = false;
    let mut applied = None;
    let mut media = None;
    loop {
        let state = mailbox.state();
        if state.is_stopped() {
            break;
        }
        if applied != Some(state) {
            // Subscriptions and all COM objects retire on their owning worker.
            media = None;
            applied = Some(state);
            reconcile = false;
            refresh_pending.store(false, Ordering::Release);
            if state.is_enabled() {
                let callback = RefreshCallback::new(
                    callback_sender.clone(),
                    Arc::clone(&refresh_pending),
                    Arc::clone(mailbox),
                    state,
                );
                match MediaWorker::start(callback) {
                    Ok(worker) => {
                        media = Some(worker);
                        refresh_pending.store(true, Ordering::Release);
                    }
                    Err(error) => publish_event(
                        signal,
                        mailbox,
                        state,
                        MediaEvent::Unavailable(error.to_string()),
                    ),
                }
            }
        }
        // Foreign calls can outlive a toggle. Recheck before doing more work,
        // and tag publications with the configuration captured before the call.
        if mailbox.state() != state {
            continue;
        }
        if let Some(worker) = &mut media
            && (refresh_pending.swap(false, Ordering::AcqRel)
                || worker.retry_in() == Some(Duration::ZERO))
        {
            worker.refresh(reconcile, signal, mailbox, state);
            reconcile = false;
        }
        if mailbox.state() != state {
            continue;
        }
        if !state.is_enabled() {
            if commands.recv().is_err() {
                break;
            }
            continue;
        }
        let retry = media.as_ref().and_then(MediaWorker::retry_in);
        let command = match commands.recv_timeout(retry.unwrap_or(Duration::from_secs(30)))
        {
            Ok(command) => command,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if media.is_none() {
                    applied = None;
                } else if retry.is_none() {
                    // Keep the existing safety refresh for missed notifications.
                    reconcile = true;
                    refresh_pending.store(true, Ordering::Release);
                }
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };
        match command {
            WorkerCommand::Wake => {}
            WorkerCommand::Execute {
                state,
                session,
                command,
            } => {
                if mailbox.accepts(state)
                    && applied == Some(state)
                    && let Some(worker) = &media
                {
                    worker.execute(session, command);
                }
            }
        }
    }
}

struct WorkerCompletion(Arc<MediaMailbox>);

impl Drop for WorkerCompletion {
    fn drop(&mut self) {
        self.0.stop();
    }
}

#[derive(Clone)]
pub(super) struct RefreshCallback {
    sender: SyncSender<WorkerCommand>,
    pending: Arc<AtomicBool>,
    mailbox: Arc<MediaMailbox>,
    state: MediaWorkerState,
}

impl RefreshCallback {
    pub(super) fn new(
        sender: SyncSender<WorkerCommand>,
        pending: Arc<AtomicBool>,
        mailbox: Arc<MediaMailbox>,
        state: MediaWorkerState,
    ) -> Self {
        Self {
            sender,
            pending,
            mailbox,
            state,
        }
    }

    pub(super) fn request(&self) {
        if !self.mailbox.accepts(self.state) || self.pending.swap(true, Ordering::AcqRel) {
            return;
        }
        // Keep the dirty flag if the bounded queue is full: the worker checks
        // it while consuming the commands that already provide a wake.
        let _ = self.sender.try_send(WorkerCommand::Wake);
    }
}

pub(super) fn publish_event(
    signal: &crate::window::interaction::WorkerSignal,
    mailbox: &MediaMailbox,
    state: MediaWorkerState,
    event: MediaEvent,
) {
    if !mailbox.publish(state, event) {
        return;
    }

    signal.notify();
}
