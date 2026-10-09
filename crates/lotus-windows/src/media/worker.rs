use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};

use lotus_media::{MediaRefresh, MediaRefreshRequests};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;

use super::session::MediaWorker;
use super::{MediaCommand, MediaEvent, MediaSessionId};
use crate::messages::MEDIA_WAKE as MEDIA_WAKE_MESSAGE;

pub(super) enum WorkerCommand {
    Refresh,
    Execute {
        session: MediaSessionId,
        command: MediaCommand,
    },
    Shutdown,
}

pub(super) fn run_worker(
    owner_thread: u32,
    commands: &Receiver<WorkerCommand>,
    callback_sender: Sender<WorkerCommand>,
    events: &Sender<MediaEvent>,
) {
    let refresh_pending = Arc::new(MediaRefreshRequests::default());
    refresh_pending.request(MediaRefresh::Properties);
    let callback = RefreshCallback::new(callback_sender, Arc::clone(&refresh_pending));
    let mut media = match MediaWorker::start(callback) {
        Ok(media) => media,
        Err(error) => {
            publish_event(
                owner_thread,
                events,
                MediaEvent::Unavailable(error.to_string()),
            );
            return;
        }
    };

    let refresh = refresh_pending.take().unwrap_or(MediaRefresh::Properties);
    media.refresh(refresh, owner_thread, events);

    while let Ok(command) = commands.recv() {
        match command {
            WorkerCommand::Refresh => {
                if let Some(refresh) = refresh_pending.take() {
                    media.refresh(refresh, owner_thread, events);
                }
            }
            WorkerCommand::Execute { session, command } => media.execute(session, command),
            WorkerCommand::Shutdown => break,
        }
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
    sender: Sender<WorkerCommand>,
    pending: Arc<MediaRefreshRequests>,
}

impl RefreshCallback {
    pub(super) fn new(
        sender: Sender<WorkerCommand>,
        pending: Arc<MediaRefreshRequests>,
    ) -> Self {
        Self { sender, pending }
    }

    pub(super) fn request(&self, refresh: MediaRefresh) {
        if !self.pending.request(refresh) {
            return;
        }
        if self.sender.send(WorkerCommand::Refresh).is_err() {
            let _ = self.pending.take();
        }
    }
}

pub(super) fn publish_event(
    owner_thread: u32,
    events: &Sender<MediaEvent>,
    event: MediaEvent,
) {
    if events.send(event).is_err() {
        return;
    }

    let _ = unsafe {
        PostThreadMessageW(owner_thread, MEDIA_WAKE_MESSAGE, WPARAM(0), LPARAM(0))
    };
}
