use std::process::Command;
use std::time::Duration;

use super::{host, shell_present};
use crate::applications::activation::{ActivationError, LaunchTicket, launch_target};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SystemCommand {
    HomeFolder,
    TaskManager,
    QuickSettings,
    AvailableNetworks,
    VolumeMixer,
    ScreenClip,
    NetworkConnections,
    DateTime,
    Restart,
    ShutDown,
}

impl SystemCommand {
    pub fn launch(self) -> Result<LaunchTicket, ActivationError> {
        let (target, arguments) = self.invocation();
        launch_target(target, arguments)
    }

    const fn invocation(self) -> (&'static str, Option<&'static str>) {
        const SHUTDOWN: &str = r"%SystemRoot%\System32\shutdown.exe";
        match self {
            Self::HomeFolder => ("%USERPROFILE%", None),
            Self::TaskManager => (r"%SystemRoot%\System32\Taskmgr.exe", None),
            Self::QuickSettings => ("ms-controlcenter:", None),
            Self::AvailableNetworks => ("ms-availablenetworks:", None),
            Self::VolumeMixer => (r"%SystemRoot%\System32\sndvol.exe", None),
            // Snipping Tool 11.2307 uses the legacy capture URI and its shell open verb.
            Self::ScreenClip => (
                "ms-screenclip:capture?mode=default&clippingMode=Rectangle",
                None,
            ),
            Self::NetworkConnections => {
                (r"%SystemRoot%\System32\control.exe", Some("ncpa.cpl"))
            }
            Self::DateTime => (
                r"%SystemRoot%\System32\rundll32.exe",
                Some("shell32.dll,Control_RunDLL timedate.cpl"),
            ),
            Self::Restart => (SHUTDOWN, Some("/r /t 0")),
            Self::ShutDown => (SHUTDOWN, Some("/s /t 0")),
        }
    }
}

/// Recovery runs synchronously even when the shell launch worker is unavailable.
pub fn return_to_windows() -> Result<(), Box<dyn std::error::Error>> {
    if host::ending_session() {
        return Ok(());
    }
    // Registration can precede the browser's ready marker. Give the child
    // two ownership checks before trusting the same unmarked HWND and PID.
    let initial = host::desktop_owner();
    let windows = host::windows_directory()?;
    let mut launched = false;
    let mut remaining = 40;
    let mut grace = 4_u8;
    loop {
        if host::ending_session() || host::running() {
            return Ok(());
        }
        if let Some(owner) = host::desktop_owner() {
            if !host::departing_browser(owner) && (Some(owner) != initial || grace == 0) {
                return Ok(());
            }
        } else if !launched && !shell_present() && !host::ending_session() {
            // A dying dock's tray may disappear after the browser. Conversely,
            // Explorer can publish its tray before registering its desktop.
            if Command::new(windows.join("explorer.exe")).spawn().is_err() {
                break;
            }
            launched = true;
            remaining = 40;
        }
        if remaining == 0 {
            break;
        }
        remaining -= 1;
        grace = grace.saturating_sub(1);
        std::thread::sleep(Duration::from_millis(250));
    }
    if !host::ending_session()
        && !host::running()
        && host::desktop_owner().is_none_or(host::departing_browser)
    {
        Command::new(windows.join(r"System32\Taskmgr.exe")).spawn()?;
        return Err("Explorer did not report a desktop. Opened Task Manager.".into());
    }
    Ok(())
}
