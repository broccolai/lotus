//! Only handle volume commands that reached the shell after foreground dispatch.
use std::cell::OnceCell;
use std::ptr::null;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};

use lotus_dock::popup::VolumeAction;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::SystemServices::{
    APPCOMMAND_ID, APPCOMMAND_VOLUME_DOWN, APPCOMMAND_VOLUME_MUTE, APPCOMMAND_VOLUME_UP,
};
use windows::Win32::UI::WindowsAndMessaging::FAPPCOMMAND_MASK;

use crate::com::SingleThreadedApartment;
use crate::diagnostics::record_diagnostic;
use crate::window::interaction::UiThreadWake;

#[derive(Default)]
pub(super) struct Commands(OnceCell<SyncSender<Request>>);

type Reading = Option<(f32, bool)>;

pub type Reply = std::sync::Arc<std::sync::OnceLock<Reading>>;

struct Request {
    when: Instant,
    command: Option<VolumeAction>,
    reply: Option<(Reply, UiThreadWake)>,
}

impl Commands {
    pub(super) fn submit(&self, payload: LPARAM) -> bool {
        // GET_APPCOMMAND_LPARAM strips device flags and ignores modifier keys.
        let [_, _, lo, hi, ..] = payload.0.to_le_bytes();
        let command =
            APPCOMMAND_ID(u32::from(u16::from_le_bytes([lo, hi])) & !FAPPCOMMAND_MASK);
        let command = match command {
            APPCOMMAND_VOLUME_DOWN => VolumeAction::Lower,
            APPCOMMAND_VOLUME_UP => VolumeAction::Raise,
            APPCOMMAND_VOLUME_MUTE => VolumeAction::Mute,
            _ => return false,
        };
        self.enqueue(Request {
            when: Instant::now(),
            command: Some(command),
            reply: None,
        })
    }

    pub(super) fn request(&self, action: Option<VolumeAction>) -> Reply {
        let reply = Reply::default();
        let command = action;
        if !self.enqueue(Request {
            when: Instant::now(),
            command,
            reply: Some((reply.clone(), UiThreadWake::runtime_continuation())),
        }) {
            let _ = reply.set(None);
        }
        reply
    }

    fn enqueue(&self, request: Request) -> bool {
        // Keep audio service calls off the tray thread. One serial queue preserves
        // wheel detents and mute ordering, and closes with the receiver.
        if self.0.get().is_none() {
            let (sender, receiver) = sync_channel::<Request>(32);
            let worker = std::thread::Builder::new()
                .name("lotus-volume".into())
                .spawn(move || {
                    for Request {
                        when,
                        command,
                        reply,
                    } in receiver
                    {
                        let result = (when.elapsed() < Duration::from_secs(1))
                            .then(|| {
                                adjust(command, reply.is_some()).unwrap_or_else(|error| {
                                    record_diagnostic("desktop.volume", &error.to_string());
                                    None
                                })
                            })
                            .flatten();
                        if let Some((slot, wake)) = reply {
                            let _ = slot.set(result);
                            let _ = wake.wake();
                        }
                    }
                });
            if let Err(error) = worker {
                record_diagnostic("desktop.volume", &error.to_string());
                return false;
            }
            let _ = self.0.set(sender);
        }
        self.0
            .get()
            .is_some_and(|sender| sender.try_send(request).is_ok())
    }
}

fn adjust(
    command: Option<VolumeAction>,
    read: bool,
) -> Result<Reading, crate::NativeError> {
    let _apartment = SingleThreadedApartment::enter()?;
    // Resolve the default on each press so changing outputs never leaves a
    // headset pinned. All interfaces are released before leaving this STA.
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        if let Some(command) = command {
            match command {
                VolumeAction::Mute => {
                    volume.SetMute(!volume.GetMute()?.as_bool(), null())?;
                }
                VolumeAction::Raise => volume.VolumeStepUp(null())?,
                VolumeAction::Lower => volume.VolumeStepDown(null())?,
                VolumeAction::Set(value) => volume
                    .SetMasterVolumeLevelScalar(f32::from(value.min(100)) / 100., null())?,
            }
        }
        if read {
            return Ok(Some((
                volume.GetMasterVolumeLevelScalar()?,
                volume.GetMute()?.as_bool(),
            )));
        }
    }
    Ok(None)
}
