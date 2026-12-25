use lotus_media::{
    MediaControls, MediaMailbox, MediaRefresh, MediaSession, MediaSessionId, MediaSnapshot,
    MediaWorkerState, PlaybackState,
};
use lotus_ui::icon::RasterIcon;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::E_FAIL;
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
    metadata: Option<SessionMetadata>,
    metadata_dirty: bool,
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
            metadata: None,
            metadata_dirty: true,
            callback,
            _apartment: apartment,
        })
    }

    pub(super) fn refresh(
        &mut self,
        refresh: MediaRefresh,
        signal: &crate::window::interaction::WorkerSignal,
        mailbox: &MediaMailbox,
        state: MediaWorkerState,
    ) {
        let session = self.manager.GetCurrentSession().ok();
        let session_changed =
            self.session.as_ref().map(MediaSession::value) != session.as_ref();

        if session_changed {
            self.session_events = None;
            self.session = session.and_then(MediaSession::new);
            self.metadata = None;
            self.metadata_dirty = true;
        }
        if self.session_events.is_none()
            && let Some(session) = &self.session
        {
            self.session_events =
                SessionEvents::subscribe(session.value().clone(), self.callback.clone())
                    .ok();
        }

        self.metadata_dirty |= refresh == MediaRefresh::Properties;
        if self.metadata_dirty
            && let Some(session) = &self.session
            && let Some((metadata, retry_artwork)) = read_metadata(session.value())
        {
            self.metadata = Some(metadata);
            self.metadata_dirty = retry_artwork;
        }
        let snapshot = self.session.as_ref().zip(self.metadata.as_ref()).and_then(
            |(session, metadata)| {
                read_snapshot(session.value(), metadata).map(|snapshot| {
                    MediaSessionSnapshot {
                        session: session.id(),
                        snapshot,
                    }
                })
            },
        );
        publish_event(signal, mailbox, state, MediaEvent::Snapshot(snapshot));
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
            current_callback.request(MediaRefresh::Properties);
            Ok(())
        });
        let current_session = manager.CurrentSessionChanged(&current_handler)?;

        let sessions_handler = TypedEventHandler::new(move |_, _| {
            callback.request(MediaRefresh::Properties);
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
            media_callback.request(MediaRefresh::Properties);
            Ok(())
        });
        let media_properties = session.MediaPropertiesChanged(&media_handler)?;

        let playback_handler = TypedEventHandler::new(move |_, _| {
            callback.request(MediaRefresh::Playback);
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

struct SessionMetadata {
    source_id: String,
    title: String,
    artist: String,
    artwork: Option<RasterIcon>,
}

fn read_metadata(
    session: &GlobalSystemMediaTransportControlsSession,
) -> Option<(SessionMetadata, bool)> {
    let properties = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let source_id = session.SourceAppUserModelId().ok()?.to_string_lossy();
    let title = properties.Title().ok()?.to_string_lossy();
    let artist = properties.Artist().ok()?.to_string_lossy();
    let (artwork, retry_artwork) = match read_artwork(&properties) {
        Ok(encoded) => (
            encoded.and_then(|encoded| {
                lotus_assets::decode_media_artwork(&source_id, &encoded).ok()
            }),
            false,
        ),
        Err(_) => (None, true),
    };
    Some((
        SessionMetadata {
            source_id,
            title,
            artist,
            artwork,
        },
        retry_artwork,
    ))
}

fn read_snapshot(
    session: &GlobalSystemMediaTransportControlsSession,
    metadata: &SessionMetadata,
) -> Option<MediaSnapshot> {
    let playback = session.GetPlaybackInfo().ok()?;
    let controls = playback.Controls().ok()?;

    Some(MediaSnapshot {
        source_id: metadata.source_id.clone(),
        title: metadata.title.clone(),
        artist: metadata.artist.clone(),
        artwork: metadata.artwork.clone(),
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
) -> Result<Option<Vec<u8>>, WindowsError> {
    let thumbnail = match properties.Thumbnail() {
        Ok(thumbnail) => thumbnail,
        // A null WinRT interface represents a player without artwork.
        Err(error) if error.code().is_ok() => return Ok(None),
        Err(error) => return Err(error),
    };
    let stream = thumbnail.OpenReadAsync()?.join()?;
    let result = (|| {
        let size = stream.Size()?;
        if size == 0 || size > MAX_ARTWORK_BYTES {
            return Ok(None);
        }
        let count = u32::try_from(size).expect("artwork byte limit fits u32");
        let input = stream.GetInputStreamAt(0)?;
        let reader = DataReader::CreateDataReader(&input)?;
        let result = (|| {
            if reader.LoadAsync(count)?.join()? != count {
                return Err(WindowsError::from_hresult(E_FAIL));
            }
            let mut artwork = vec![0; count as usize];
            reader.ReadBytes(&mut artwork)?;
            Ok(Some(artwork))
        })();
        let _ = reader.Close();
        result
    })();
    let _ = stream.Close();
    result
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
