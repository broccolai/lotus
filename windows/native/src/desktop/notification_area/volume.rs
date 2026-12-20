//! Only handle volume commands that reached the shell after foreground dispatch.
use std::cell::OnceCell;
use std::ptr::null;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};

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

#[derive(Default)]
pub(super) struct Commands(OnceCell<SyncSender<(Instant, APPCOMMAND_ID)>>);

impl Commands {
    pub(super) fn submit(&self, payload: LPARAM) -> bool {
        // GET_APPCOMMAND_LPARAM strips device flags and ignores modifier keys.
        let [_, _, lo, hi, ..] = payload.0.to_le_bytes();
        let command =
            APPCOMMAND_ID(u32::from(u16::from_le_bytes([lo, hi])) & !FAPPCOMMAND_MASK);
        if !matches!(
            command,
            APPCOMMAND_VOLUME_DOWN | APPCOMMAND_VOLUME_UP | APPCOMMAND_VOLUME_MUTE
        ) {
            return false;
        }
        // Keep audio service calls off the tray thread. One serial queue preserves
        // wheel detents and mute ordering, and closes with the receiver.
        if self.0.get().is_none() {
            let (sender, receiver) = sync_channel::<(Instant, APPCOMMAND_ID)>(32);
            let worker = std::thread::Builder::new()
                .name("lotus-volume".into())
                .spawn(move || {
                    for (when, command) in receiver {
                        if when.elapsed() < Duration::from_secs(1)
                            && let Err(error) = adjust(command)
                        {
                            record_diagnostic("desktop.volume", &error.to_string());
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
            .is_some_and(|sender| sender.try_send((Instant::now(), command)).is_ok())
    }
}

fn adjust(command: APPCOMMAND_ID) -> Result<(), crate::NativeError> {
    let _apartment = SingleThreadedApartment::enter()?;
    // Resolve the default on each press so changing outputs never leaves a
    // headset pinned. All interfaces are released before leaving this STA.
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        match command {
            APPCOMMAND_VOLUME_MUTE => {
                volume.SetMute(!volume.GetMute()?.as_bool(), null())?;
            }
            APPCOMMAND_VOLUME_UP => volume.VolumeStepUp(null())?,
            APPCOMMAND_VOLUME_DOWN => volume.VolumeStepDown(null())?,
            _ => unreachable!(),
        }
    }
    Ok(())
}
