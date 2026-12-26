//! A controller lives on one STA. Daily sign-in and one-use component
//! trials share thread shutdown, but start different Windows services.
use std::io;
use std::os::windows::io::AsRawHandle;
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{GetCurrentThreadId, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};

use super::{native_trial, verify_native_trial, view_process};
use crate::diagnostics::{record_diagnostic, record_message};

const LOG: &str = "shell.native_trial";

enum Stop {
    Desktop,
    Browser(Sender<()>),
    Trial(Sender<()>),
}

// An unexpected exit must unwind the browser too, even on a panic.
// During normal teardown the browser has already left its message loop.
struct BrowserPump {
    thread: u32,
    stopping: Receiver<()>,
}

impl Drop for BrowserPump {
    fn drop(&mut self) {
        if matches!(self.stopping.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            // SAFETY: The browser owns the live controller during its pump.
            unsafe {
                let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub struct NativeController {
    thread: Option<JoinHandle<bool>>,
    id: Receiver<u32>,
    started: Receiver<()>,
    stop: Stop,
}

impl NativeController {
    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Consume the controller's single successful Start notification without waiting.
    pub fn take_started(&self) -> bool {
        self.started.try_recv().is_ok()
    }

    /// The fallback supervisor has no browser to pump during startup.
    pub fn begin_desktop() -> io::Result<Self> {
        let (notify, startup) = mpsc::sync_channel(1);
        let controller = Self::embedded(Stop::Desktop, None, move |result| {
            let _ = notify.send(result);
        })?;
        startup
            .recv_timeout(Duration::from_secs(40))
            .map_err(io::Error::other)?
            .map_err(io::Error::other)?;
        Ok(controller)
    }

    /// Shell32 can synchronously call the browser STA during Start. Return
    /// immediately so it can pump. The supervisor bounds child startup.
    pub(super) fn begin_browser(window: HWND) -> io::Result<Self> {
        let (stop, stopping) = mpsc::channel();
        let pump = BrowserPump {
            thread: unsafe { GetCurrentThreadId() },
            stopping,
        };
        let address = window.0.expose_provenance();
        Self::embedded(Stop::Browser(stop), Some(pump), move |result| {
            let window = HWND(std::ptr::with_exposed_provenance_mut(address));
            if let Err(error) =
                result.and_then(|()| view_process::ready(window).map_err(|e| e.to_string()))
            {
                record_message(LOG, &error);
                // SAFETY: This callback runs on the controller's own STA.
                unsafe { windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(1) };
            }
        })
    }

    fn embedded(
        stop: Stop,
        browser: Option<BrowserPump>,
        notify: impl FnOnce(Result<(), String>) + Send + 'static,
    ) -> io::Result<Self> {
        let (tx, id) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("lotus-desktop-services".into())
            .spawn(move || {
                let _browser = browser;
                let _ = tx.send(unsafe { GetCurrentThreadId() });
                // Validate registrations and hash system DLLs before activation,
                // without doing disk I/O on the browser's message thread.
                if let Err(error) = verify_native_trial() {
                    notify(Err(error.to_string()));
                    return false;
                }
                let startup = move |result: Result<(), String>| {
                    if result.is_ok() {
                        super::start_route::attach();
                        record_diagnostic(LOG, "Windows controller started");
                        let _ = ready.send(());
                    }
                    notify(result);
                };
                let picker = super::replaces_snap()
                    .then_some(super::start_route::snap_picker as fn());
                record_diagnostic(
                    LOG,
                    if picker.is_some() {
                        "Starting Windows controller with Lotus Win+Z"
                    } else {
                        "Starting Windows controller with Win+Z reserved"
                    },
                );
                nickel_uwu::run_embedded_host(startup, false, picker) == ExitCode::SUCCESS
            })?;
        Ok(Self {
            thread: Some(thread),
            id,
            started,
            stop,
        })
    }

    pub fn begin_trial(dock: u32) -> io::Result<Self> {
        let (tx, id) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let (stop, requested) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("lotus-native-trial".into())
            .spawn(
                move || match native_trial::run(dock, &tx, &ready, &requested) {
                    Ok(()) => true,
                    Err(error) => {
                        record_message(LOG, &format!("Controller failed: {error}"));
                        false
                    }
                },
            )?;
        Ok(Self {
            thread: Some(thread),
            id,
            started,
            stop: Stop::Trial(stop),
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
                    Stop::Trial(stop) if stop.send(()).is_ok() => native_trial::STOP,
                    Stop::Browser(stop) if stop.send(()).is_ok() => WM_QUIT,
                    Stop::Desktop => WM_QUIT,
                    _ => return false,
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

impl Drop for NativeController {
    fn drop(&mut self) {
        self.stop_thread();
    }
}
