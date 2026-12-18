//! Session-scoped. Use Microsoft's controller from the desktop owner, with
//! no Explorer process, custom class registration, or persistent COM settings.
#![allow(
    clippy::transmute_ptr_to_ptr,
    reason = "windows-core interface expansion"
)]
use std::ffi::c_void;
use std::os::windows::io::AsRawHandle;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Threading::{GetCurrentThreadId, WaitForSingleObject};
use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{
    GetShellWindow, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP,
};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, interface};

use super::verified;
use crate::diagnostics::{record_diagnostic, record_message};
#[cfg(debug_assertions)]
mod lab;
#[cfg(debug_assertions)]
pub(super) use lab::is_disposable_guest;
mod monitors;
mod selection;
#[cfg(debug_assertions)]
mod snap;
#[cfg(debug_assertions)]
pub use snap::check_native_snap;

use crate::interaction::next_message;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const LOG: &str = "shell.native_trial";
const STOP: u32 = WM_APP + 93;
const CONTROLLER: GUID = GUID::from_u128(0x23650f94_13b8_4f39_b2c3_817e6564a756);
const BROKER_HOST: GUID = GUID::from_u128(0x4075b76f_fcdc_43b6_b0b9_5a005b38b335);

// Private ABI verified against this build. Never start the default configuration.
#[interface("d6948331-eaf5-4365-86ac-d8d1d03b4600")]
unsafe trait IController: IUnknown {
    fn start(&self) -> HRESULT;
    fn stop(&self) -> HRESULT;
    fn set_creation_behavior(&self, behavior: *mut c_void) -> HRESULT;
}

pub fn verify_native_trial() -> Result<()> {
    verified::verify_trial_classes()?;
    #[cfg(debug_assertions)]
    lab::prepare()?;
    verified::verify(
        &[CONTROLLER, BROKER_HOST],
        "Windows.ImmersiveShell.ServiceProvider.dll",
        [
            0xf0, 0xd9, 0x73, 0x01, 0x71, 0xf5, 0xe0, 0x7a, 0x83, 0x86, 0xa3, 0xe4, 0xa8,
            0x98, 0x7d, 0x0f, 0x29, 0x6d, 0x08, 0x91, 0xd5, 0xb9, 0x80, 0xbe, 0xc9, 0x87,
            0x89, 0x3d, 0xe8, 0x8e, 0xd4, 0xd0,
        ],
    )
}

pub struct NativeTrial {
    thread: Option<JoinHandle<bool>>,
    id: Receiver<u32>,
    started: Receiver<()>,
    stop: Option<Sender<()>>,
}

impl NativeTrial {
    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Consume the controller's single successful Start notification without waiting.
    pub fn take_started(&self) -> bool {
        self.started.try_recv().is_ok()
    }

    /// Start the shell STA before the wallpaper and dock register their windows.
    pub fn begin_desktop() -> std::io::Result<Self> {
        use std::io::Error;
        use std::process::ExitCode;

        verify_native_trial().map_err(|error| Error::other(error.to_string()))?;
        let (tx, id) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let (notify, startup) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("lotus-desktop-services".into())
            .spawn(move || {
                // SAFETY: The id is consumed only while this thread is owned.
                let _ = tx.send(unsafe { GetCurrentThreadId() });
                nickel_uwu::run_embedded_host(notify, false) == ExitCode::SUCCESS
            })?;
        let controller = Self {
            thread: Some(thread),
            id,
            started,
            stop: None,
        };
        startup
            .recv_timeout(Duration::from_secs(40))
            .map_err(Error::other)?
            .map_err(Error::other)?;
        ready.send(()).map_err(Error::other)?;
        record_message(LOG, "Native desktop services ready");
        Ok(controller)
    }

    pub fn begin(dock: u32) -> std::io::Result<Self> {
        let (tx, id) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let (stop, requested) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("lotus-native-trial".into())
            .spawn(move || match run(dock, &tx, &ready, &requested) {
                Ok(()) => true,
                Err(error) => {
                    record_message(LOG, &format!("Controller failed: {error}"));
                    false
                }
            })?;
        Ok(Self {
            thread: Some(thread),
            id,
            started,
            stop: Some(stop),
        })
    }

    /// Only the supervisor's requested stop and a clean thread exit count.
    pub fn shutdown(mut self) -> bool {
        self.stop_thread()
    }

    fn stop_thread(&mut self) -> bool {
        let Some(thread) = self.thread.take() else {
            return false;
        };
        if thread.is_finished() {
            return false;
        }
        let posted = self
            .id
            .recv_timeout(Duration::from_millis(250))
            .is_ok_and(|id| {
                let message = match &self.stop {
                    Some(stop) if stop.send(()).is_ok() => STOP,
                    Some(_) => return false,
                    None => windows::Win32::UI::WindowsAndMessaging::WM_QUIT,
                };
                !thread.is_finished()
                    && unsafe { PostThreadMessageW(id, message, WPARAM(0), LPARAM(0)) }
                        .is_ok()
            });
        // Wait for OS thread termination, including thread-local destructors,
        // before joining. The JoinHandle owns the handle throughout this wait.
        if unsafe { WaitForSingleObject(HANDLE(thread.as_raw_handle()), 2000) }
            != WAIT_OBJECT_0
        {
            record_message(LOG, "Controller shutdown timed out or wait failed");
            return false;
        }
        posted && matches!(thread.join(), Ok(true))
    }
}

impl Drop for NativeTrial {
    fn drop(&mut self) {
        self.stop_thread();
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // Balanced with successful RoInitialize on this thread.
        unsafe { RoUninitialize() };
    }
}

fn create() -> Result<IController> {
    let controller: IController =
        unsafe { CoCreateInstance(&CONTROLLER, None, CLSCTX_INPROC_SERVER)? };
    let selection = selection::limited();
    // SetCreationBehavior retains its own COM reference before returning.
    unsafe { controller.set_creation_behavior(selection.as_raw()).ok()? };
    Ok(controller)
}

fn run(
    dock: u32,
    tx: &Sender<u32>,
    ready: &Sender<()>,
    requested: &Receiver<()>,
) -> Result<()> {
    let mut msg = MSG::default();
    let _ = unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_NOREMOVE) };
    tx.send(unsafe { GetCurrentThreadId() })?;
    verify_native_trial()?;
    let exe = std::env::current_exe()?;
    if !super::selected_by_policy(&exe)
        || super::ending_session()
        || super::another_desktop(dock)
        || !super::responsive(dock)
        || super::host() != Some(unsafe { GetShellWindow() })
    {
        return Err("Expected an active, supervised Lotus sign-in".into());
    }
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    let _apartment = Apartment;
    let controller = create()?;
    record_diagnostic(LOG, "Starting limited desktop services");
    // The controller stays on its creator thread through shutdown.
    unsafe { controller.start().ok()? };
    record_diagnostic(LOG, "Controller Start returned success");
    // Even if the supervisor disappeared during Start, balance it with Stop.
    let outcome = (|| -> Result<()> {
        ready.send(())?;
        pump()?;
        requested.try_recv()?;
        Ok(())
    })();
    unsafe { controller.stop().ok()? };
    record_diagnostic(LOG, "Controller stopped");
    outcome
}

fn pump() -> Result<()> {
    while let Some(message) = next_message()? {
        if message.is_thread_message() && message.id() == STOP {
            return Ok(());
        }
        message.dispatch();
    }
    Err("Controller message loop exited before shutdown".into())
}

#[interface("4d4c1e64-e410-4faa-bafa-59ca069bfec2")]
unsafe trait IMonitorManager: IUnknown {
    fn count(&self, count: *mut u32) -> HRESULT;
}

const MONITOR_SERVICE: GUID = GUID::from_u128(0x47094e3a_0cf2_430f_806f_cf9e4f0f12dd);

fn monitor_count(
    provider: &windows::Win32::System::Com::IServiceProvider,
) -> windows::core::Result<u32> {
    // The verified monitor interface returns a count in its first method.
    let manager: IMonitorManager = unsafe { provider.QueryService(&MONITOR_SERVICE)? };
    let mut count = 0;
    unsafe { manager.count(&raw mut count).ok()? };
    Ok(count)
}

pub fn check_native_services() -> Result<()> {
    use windows::Graphics::Capture::GraphicsCaptureItem;
    use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, IServiceProvider};
    use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
    const SHELL: GUID = GUID::from_u128(0xc2f03a33_21f5_47fa_b4bb_156362a2f239);
    verify_native_trial()?;
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    let _apartment = Apartment;
    let provider: IServiceProvider =
        unsafe { CoCreateInstance(&SHELL, None, CLSCTX_LOCAL_SERVER)? };
    let count = monitor_count(&provider)?;
    let displays = crate::platform::windows::display::all_displays()?;
    record_diagnostic(
        LOG,
        &format!(
            "External monitor service count={count}, Win32 count={}",
            displays.len()
        ),
    );
    if count == 0 || count as usize != displays.len() {
        return Err("ImmersiveShell and Win32 displays do not agree".into());
    }
    // Only validate metadata for the Microsoft selector. No frame pool or capture
    // session is created, and no pixels or window titles are requested.
    let factory =
        windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    let mut ready = 0;
    for (index, display) in displays.iter().enumerate() {
        let item =
            unsafe { factory.CreateForMonitor::<GraphicsCaptureItem>(display.monitor()) };
        match item.and_then(|target| target.Size()) {
            Ok(size) if size.Width > 0 && size.Height > 0 => ready += 1,
            Ok(_) => record_message(LOG, &format!("Display {index} has no usable size")),
            Err(error) => {
                record_message(LOG, &format!("Display {index} capture item: {error}"));
            }
        }
    }
    record_diagnostic(
        LOG,
        &format!("Microsoft capture items ready={ready}/{count}"),
    );
    if ready != count {
        return Err("Microsoft capture items unavailable".into());
    }
    Ok(())
}
