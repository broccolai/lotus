//! Shell32 and the controller share a child process. Keep third-party desktop
//! extensions outside the supervisor and dock so both survive a child crash.
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetPropW, GetShellWindow, GetWindowThreadProcessId, PostThreadMessageW, RemovePropW,
    SetPropW, WM_QUIT,
};
use windows::core::{PCWSTR, w};

use super::{Supervisor, desktop_view};
use crate::diagnostics::record_message;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const CHILD: PCWSTR = w!("Lotus.DesktopView.Process");
const READY: PCWSTR = w!("Lotus.DesktopView.Ready");
const LOG: &str = "shell.desktop_view";

pub(super) fn owns(host: HWND, pid: u32) -> bool {
    // SAFETY: This is a scalar process ID on the verified host window.
    pid != 0 && unsafe { GetPropW(host, CHILD) }.0.addr() == pid as usize
}

fn available(host: HWND) -> bool {
    // The dock may already be running when replacing a crashed browser.
    let dock = unsafe { GetPropW(host, super::RESPONSIVE_DOCK) }.0.addr();
    !super::desktop_present()
        && !super::another_tray(u32::try_from(dock).unwrap_or_default())
}

pub(super) fn ready(window: HWND) -> Result<()> {
    // SAFETY: Publish only on our own registered desktop. The browser STA
    // owns the window while the controller reports readiness.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&raw mut pid));
        if pid != std::process::id() || GetShellWindow() != window {
            return Err("Desktop registration lost".into());
        }
        SetPropW(window, READY, Some(HANDLE(window.0)))?;
    }
    Ok(())
}

pub fn run_desktop_view() -> Result<()> {
    let parent = Supervisor::inherited().ok_or("Missing view supervisor")?;
    let host = parent.window().ok_or("Missing recovery window")?;
    let deadline = Instant::now() + Duration::from_secs(2);
    while !owns(host, std::process::id()) {
        if Instant::now() >= deadline {
            return Err("Desktop child not claimed".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if !parent.active_sign_in() || !available(host) {
        return Err("Desktop already owned".into());
    }
    super::verified::verify(&[], "shell32.dll", desktop_view::SHELL32)?;
    let pid = parent.pid;
    // The child must not obstruct Explorer recovery if the supervisor dies.
    std::thread::Builder::new()
        .name("desktop-owner".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(500));
                if !parent
                    .window()
                    .is_some_and(|window| owns(window, std::process::id()))
                {
                    std::process::exit(1);
                }
            }
        })?;
    desktop_view::start(pid)
}

pub(super) struct DesktopView {
    host: HWND,
    child: Child,
    restarted: bool,
}

impl DesktopView {
    pub(super) fn start(host: HWND) -> Option<Self> {
        Self::spawn(host)
            .map_err(|error| record_message(LOG, &error.to_string()))
            .ok()
    }

    fn spawn(host: HWND) -> Result<Self> {
        if !available(host) || super::ending_session() {
            return Err("Desktop unavailable".into());
        }
        let mut command = Command::new(std::env::current_exe()?);
        super::attach(&mut command, false);
        let mut view = Self {
            host,
            child: command.arg("--desktop-view").spawn()?,
            restarted: false,
        };
        // SAFETY: The host outlives this child guard, including all error exits.
        unsafe {
            SetPropW(
                host,
                CHILD,
                Some(HANDLE(std::ptr::without_provenance_mut(
                    view.child.id() as usize
                ))),
            )?;
        }
        let deadline = Instant::now() + Duration::from_secs(45);
        while Instant::now() < deadline {
            if view.child.try_wait()?.is_some() {
                return Err("Desktop child exited before readiness".into());
            }
            if view.thread().is_some() {
                return Ok(view);
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        Err("Timed out waiting for Windows desktop".into())
    }

    fn thread(&self) -> Option<u32> {
        let mut pid = 0;
        // SAFETY: Only address the registered shell in our retained child process.
        unsafe {
            let window = GetShellWindow();
            let tid = GetWindowThreadProcessId(window, Some(&raw mut pid));
            (tid != 0 && pid == self.child.id() && GetPropW(window, READY).0 == window.0)
                .then_some(tid)
        }
    }

    pub(super) fn original_ready(&self) -> bool {
        !self.restarted && self.thread().is_some()
    }

    pub(super) fn maintain(&mut self) -> bool {
        if matches!(self.child.try_wait(), Ok(None)) {
            return true;
        }
        if !self.restarted
            && let Some(mut next) = Self::start(self.host)
        {
            next.restarted = true;
            *self = next;
            record_message(LOG, "Desktop child replaced");
            return true;
        }
        record_message(LOG, "Returning to recovery wallpaper");
        false
    }
}

impl DesktopView {
    pub(super) fn stop(&mut self) -> bool {
        if matches!(self.child.try_wait(), Ok(None)) {
            if let Some(tid) = self.thread() {
                // SAFETY: Ask the child's desktop STA to leave its message loop.
                let _ = unsafe { PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)) };
                let until = Instant::now() + Duration::from_secs(4);
                while Instant::now() < until && matches!(self.child.try_wait(), Ok(None)) {
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
            if let Ok(Some(status)) = self.child.try_wait() {
                return status.success() && !self.restarted;
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        false
    }
}
impl Drop for DesktopView {
    fn drop(&mut self) {
        self.stop();
        if owns(self.host, self.child.id()) {
            // SAFETY: A replacement child may already own the registration.
            let _ = unsafe { RemovePropW(self.host, CHILD) };
        }
    }
}
