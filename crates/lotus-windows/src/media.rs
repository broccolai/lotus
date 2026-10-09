mod session;
mod worker;

use std::sync::Arc;
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::thread;

use lotus_media::MediaMailbox;
pub use lotus_media::{MediaEvent, MediaSessionId, MediaSessionSnapshot};
use thiserror::Error;

pub use self::worker::is_media_wake;
use self::worker::{WorkerCommand, current_thread_id, run_worker};
use crate::background_worker::{BackgroundWorker, WorkerJoinPolicy};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaCommand {
    Previous,
    Play,
    Pause,
    Next,
}

#[derive(Debug, Error)]
pub enum MediaControllerError {
    #[error("Lotus could not start its media worker: {0}")]
    Start(#[from] std::io::Error),
    #[error("the Lotus media worker is no longer available")]
    Disconnected,
    #[error("the Lotus media command queue is full")]
    Busy,
}

pub struct MediaController {
    commands: SyncSender<WorkerCommand>,
    mailbox: Arc<MediaMailbox>,
    worker: BackgroundWorker,
}

impl MediaController {
    pub fn start() -> Result<Self, MediaControllerError> {
        let owner_thread = current_thread_id();
        let (command_sender, command_receiver) = mpsc::sync_channel(32);
        let mailbox = Arc::new(MediaMailbox::new(true));
        let worker_mailbox = Arc::clone(&mailbox);
        let callback_sender = command_sender.clone();
        let worker = thread::Builder::new()
            .name("lotus-media-controls".into())
            .spawn(move || {
                run_worker(
                    owner_thread,
                    &command_receiver,
                    &callback_sender,
                    &worker_mailbox,
                );
            })?;

        let stop_sender = command_sender.clone();
        let stop_mailbox = Arc::clone(&mailbox);
        Ok(Self {
            commands: command_sender,
            mailbox,
            worker: BackgroundWorker::new(
                worker,
                WorkerJoinPolicy::WhenFinished,
                move || {
                    stop_mailbox.stop();
                    let _ = stop_sender.try_send(WorkerCommand::Wake);
                },
            ),
        })
    }

    pub fn is_running(&self) -> bool {
        self.worker.is_running()
    }

    pub fn set_enabled(&self, enabled: bool) {
        if self.mailbox.set_enabled(enabled) {
            // A full queue already has work to wake the worker. Configuration
            // and stop state are checked before every queued command.
            let _ = self.commands.try_send(WorkerCommand::Wake);
        }
    }

    pub fn execute(
        &self,
        session: MediaSessionId,
        command: MediaCommand,
    ) -> Result<(), MediaControllerError> {
        let state = self.mailbox.state();
        if !state.is_enabled() || !self.is_running() {
            return Err(MediaControllerError::Disconnected);
        }
        self.commands
            .try_send(WorkerCommand::Execute {
                state,
                session,
                command,
            })
            .map_err(|error| match error {
                TrySendError::Full(_) => MediaControllerError::Busy,
                TrySendError::Disconnected(_) => MediaControllerError::Disconnected,
            })
    }

    pub fn drain_events(&self) -> impl Iterator<Item = MediaEvent> + '_ {
        self.mailbox.take().into_iter()
    }
}

impl Drop for MediaController {
    fn drop(&mut self) {
        self.worker.shutdown();
    }
}
