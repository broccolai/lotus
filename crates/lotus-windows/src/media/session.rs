use std::sync::mpsc::Sender;

use lotus_media::{
    MediaControls, MediaSession, MediaSessionId, MediaSnapshot, PlaybackState,
};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::core::Error as WindowsError;

use super::worker::{RefreshCallback, publish_event};
use super::{MediaCommand, MediaEvent, MediaSessionSnapshot};

const MAX_ARTWORK_BYTES: u64 = 8 * 1024 * 1024;

pub(super) struct MediaWorker {
    manager: GlobalSystemMediaTransportControlsSessionManager,
    _manager_events: ManagerEvents,
    session: Option<MediaSession<GlobalSystemMediaTransportControlsSession>>,
    session_events: Option<SessionEvents>,
    callback: RefreshCallback,
    // Fields drop in declaration order: unsubscribe and release COM objects first.
    _apartment: WinRtApartment,
}

impl MediaWorker {
    pub(super) fn start(callback: RefreshCallback) -> Result<Self, WindowsError> {
        let apartment = WinRtApartment::enter()?;
        let manager =
            GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?;
        let manager_events = ManagerEvents::subscribe(manager.clone(), callback.clone())?;

        Ok(Self {
            manager,
            _manager_events: manager_events,
            session: None,
            session_events: None,
            callback,
            _apartment: apartment,
        })
    }

    pub(super) fn refresh(&mut self, owner_thread: u32, events: &Sender<MediaEvent>) {
        let session = self.manager.GetCurrentSession().ok();
        let session_changed =
            self.session.as_ref().map(MediaSession::value) != session.as_ref();

        if session_changed {
            self.session_events = None;
            self.session = session.and_then(MediaSession::new);
        }
        if self.session_events.is_none()
            && let Some(session) = &self.session
        {
            self.session_events =
                SessionEvents::subscribe(session.value().clone(), self.callback.clone())
                    .ok();
        }

        let snapshot = self.session.as_ref().and_then(|session| {
            read_snapshot(session.value()).map(|snapshot| MediaSessionSnapshot {
                session: session.id(),
                snapshot,
            })
        });
        publish_event(owner_thread, events, MediaEvent::Snapshot(snapshot));
    }

    pub(super) fn execute(&self, requested: MediaSessionId, command: MediaCommand) {
        let Ok(current) = self.manager.GetCurrentSession() else {
            return;
        };
        let Some(session) = self
            .session
            .as_ref()
            .and_then(|session| session.resolve(requested, &current))
        else {
            return;
        };

        let result = match command {
            MediaCommand::Previous => session.TrySkipPreviousAsync(),
            MediaCommand::Play => session.TryPlayAsync(),
            MediaCommand::Pause => session.TryPauseAsync(),
            MediaCommand::Next => session.TrySkipNextAsync(),
        };
        if let Ok(operation) = result {
            let _ = operation.join();
        }
    }
}

struct ManagerEvents {
    manager: GlobalSystemMediaTransportControlsSessionManager,
    current_session: i64,
    sessions: i64,
}

impl ManagerEvents {
    fn subscribe(
        manager: GlobalSystemMediaTransportControlsSessionManager,
        callback: RefreshCallback,
    ) -> Result<Self, WindowsError> {
        let current_callback = callback.clone();
        let current_handler = TypedEventHandler::new(move |_, _| {
            current_callback.request();
            Ok(())
        });
        let current_session = manager.CurrentSessionChanged(&current_handler)?;

        let sessions_handler = TypedEventHandler::new(move |_, _| {
            callback.request();
            Ok(())
        });
        let sessions = match manager.SessionsChanged(&sessions_handler) {
            Ok(token) => token,
            Err(error) => {
                let _ = manager.RemoveCurrentSessionChanged(current_session);
                return Err(error);
            }
        };

        Ok(Self {
            manager,
            current_session,
            sessions,
        })
    }
}

impl Drop for ManagerEvents {
    fn drop(&mut self) {
        let _ = self.manager.RemoveSessionsChanged(self.sessions);
        let _ = self
            .manager
            .RemoveCurrentSessionChanged(self.current_session);
    }
}

struct SessionEvents {
    session: GlobalSystemMediaTransportControlsSession,
    media_properties: i64,
    playback_info: i64,
}

impl SessionEvents {
    fn subscribe(
        session: GlobalSystemMediaTransportControlsSession,
        callback: RefreshCallback,
    ) -> Result<Self, WindowsError> {
        let media_callback = callback.clone();
        let media_handler = TypedEventHandler::new(move |_, _| {
            media_callback.request();
            Ok(())
        });
        let media_properties = session.MediaPropertiesChanged(&media_handler)?;

        let playback_handler = TypedEventHandler::new(move |_, _| {
            callback.request();
            Ok(())
        });
        let playback_info = match session.PlaybackInfoChanged(&playback_handler) {
            Ok(token) => token,
            Err(error) => {
                let _ = session.RemoveMediaPropertiesChanged(media_properties);
                return Err(error);
            }
        };

        Ok(Self {
            session,
            media_properties,
            playback_info,
        })
    }
}

impl Drop for SessionEvents {
    fn drop(&mut self) {
        let _ = self.session.RemovePlaybackInfoChanged(self.playback_info);
        let _ = self
            .session
            .RemoveMediaPropertiesChanged(self.media_properties);
    }
}

fn read_snapshot(
    session: &GlobalSystemMediaTransportControlsSession,
) -> Option<MediaSnapshot> {
    let properties = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let playback = session.GetPlaybackInfo().ok()?;
    let controls = playback.Controls().ok()?;

    Some(MediaSnapshot {
        source_id: session.SourceAppUserModelId().ok()?.to_string_lossy(),
        title: properties.Title().ok()?.to_string_lossy(),
        artist: properties.Artist().ok()?.to_string_lossy(),
        artwork: read_artwork(&properties),
        playback: playback
            .PlaybackStatus()
            .map_or(PlaybackState::Stopped, playback_state),
        controls: MediaControls {
            previous: controls.IsPreviousEnabled().unwrap_or(false),
            play: controls.IsPlayEnabled().unwrap_or(false),
            pause: controls.IsPauseEnabled().unwrap_or(false),
            next: controls.IsNextEnabled().unwrap_or(false),
        },
    })
}

fn read_artwork(
    properties: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<Vec<u8>> {
    let stream = properties
        .Thumbnail()
        .ok()?
        .OpenReadAsync()
        .ok()?
        .join()
        .ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > MAX_ARTWORK_BYTES {
        return None;
    }

    let count = u32::try_from(size).ok()?;
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = reader.LoadAsync(count).ok()?.join().ok()?;
    if loaded != count {
        let _ = reader.Close();
        let _ = stream.Close();
        return None;
    }

    let mut artwork = vec![0; count as usize];
    let read = reader.ReadBytes(&mut artwork).is_ok();
    let _ = reader.Close();
    let _ = stream.Close();
    read.then_some(artwork)
}

fn playback_state(
    status: GlobalSystemMediaTransportControlsSessionPlaybackStatus,
) -> PlaybackState {
    if status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing {
        PlaybackState::Playing
    } else if status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused {
        PlaybackState::Paused
    } else {
        PlaybackState::Stopped
    }
}

struct WinRtApartment;

impl WinRtApartment {
    fn enter() -> Result<Self, WindowsError> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }?;
        Ok(Self)
    }
}

impl Drop for WinRtApartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}
