use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::Duration;

use lotus_media::{MediaMailbox, MediaRefresh, MediaRefreshRequests, MediaWorkerState};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;

use super::session::MediaWorker;
use super::{MediaCommand, MediaEvent, MediaSessionId};
use crate::messages::MEDIA_WAKE as MEDIA_WAKE_MESSAGE;

pub(super) enum WorkerCommand {
    Wake,
    Execute {
        state: MediaWorkerState,
        session: MediaSessionId,
        command: MediaCommand,
    },
}

pub(super) fn run_worker(
    owner_thread: u32,
    commands: &Receiver<WorkerCommand>,
    callback_sender: &SyncSender<WorkerCommand>,
    mailbox: &Arc<MediaMailbox>,
) {
    let _completion = WorkerCompletion(Arc::clone(mailbox));
    let refresh_pending = Arc::new(MediaRefreshRequests::default());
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
            let _ = refresh_pending.take();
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
                        refresh_pending.request(MediaRefresh::Properties);
                    }
                    Err(error) => publish_event(
                        owner_thread,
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
            && let Some(refresh) = refresh_pending.take()
        {
            worker.refresh(refresh, owner_thread, mailbox, state);
        }
        if mailbox.state() != state {
            continue;
        }
        let command = match commands.recv_timeout(Duration::from_secs(30)) {
            Ok(command) => command,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if state.is_enabled() {
                    if media.is_none() {
                        applied = None;
                    } else {
                        refresh_pending.request(MediaRefresh::Properties);
                    }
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

pub const fn is_media_wake(message: u32) -> bool {
    message == MEDIA_WAKE_MESSAGE
}

pub(super) fn current_thread_id() -> u32 {
    unsafe { GetCurrentThreadId() }
}

#[derive(Clone)]
pub(super) struct RefreshCallback {
    sender: SyncSender<WorkerCommand>,
    pending: Arc<MediaRefreshRequests>,
    mailbox: Arc<MediaMailbox>,
    state: MediaWorkerState,
}

impl RefreshCallback {
    pub(super) fn new(
        sender: SyncSender<WorkerCommand>,
        pending: Arc<MediaRefreshRequests>,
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

    pub(super) fn request(&self, refresh: MediaRefresh) {
        if !self.mailbox.accepts(self.state) || !self.pending.request(refresh) {
            return;
        }
        // Keep the dirty flag if the bounded queue is full: the worker checks
        // it while consuming the commands that already provide a wake.
        let _ = self.sender.try_send(WorkerCommand::Wake);
    }
}

pub(super) fn publish_event(
    owner_thread: u32,
    mailbox: &MediaMailbox,
    state: MediaWorkerState,
    event: MediaEvent,
) {
    if !mailbox.publish(state, event) {
        return;
    }

    let _ = unsafe {
        PostThreadMessageW(owner_thread, MEDIA_WAKE_MESSAGE, WPARAM(0), LPARAM(0))
    };
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn a_full_command_queue_keeps_the_properties_refresh_pending() {
        let (sender, receiver) = mpsc::sync_channel(1);
        sender.try_send(WorkerCommand::Wake).unwrap();
        let pending = Arc::new(MediaRefreshRequests::default());
        let mailbox = Arc::new(MediaMailbox::new(true));
        let callback = RefreshCallback::new(
            sender,
            Arc::clone(&pending),
            Arc::clone(&mailbox),
            mailbox.state(),
        );

        callback.request(MediaRefresh::Playback);
        callback.request(MediaRefresh::Properties);

        assert!(matches!(receiver.try_recv(), Ok(WorkerCommand::Wake)));
        assert_eq!(pending.take(), Some(MediaRefresh::Properties));
        assert_eq!(pending.take(), None);
    }

    #[test]
    fn callbacks_from_a_retired_configuration_cannot_schedule_work() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let pending = Arc::new(MediaRefreshRequests::default());
        let mailbox = Arc::new(MediaMailbox::new(true));
        let callback = RefreshCallback::new(
            sender,
            Arc::clone(&pending),
            Arc::clone(&mailbox),
            mailbox.state(),
        );
        mailbox.set_enabled(false);
        mailbox.set_enabled(true);

        callback.request(MediaRefresh::Properties);

        assert_eq!(pending.take(), None);
        assert!(matches!(
            receiver.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
    }
}
