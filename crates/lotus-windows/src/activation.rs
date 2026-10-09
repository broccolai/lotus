use std::ffi::c_void;
use std::path::Path;
use std::ptr;
use std::time::Instant;

use lotus_core::activation::ActivationDecision;
use lotus_core::dock::DockItem;
use lotus_core::window::{TrackedWindowKey, WindowId};
use thiserror::Error;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::{SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsIconic, IsWindow, PostMessageW, SC_CLOSE, SW_MINIMIZE,
    SW_RESTORE, SW_SHOWNORMAL, ShowWindowAsync, WM_SYSCOMMAND,
};
use windows::core::{BOOL, PCWSTR};

use super::launch::expand_environment_variables;
use crate::NativeError;
use crate::interaction::{FocusClaim, activate_exact_window};

mod force_close;

#[link(name = "user32")]
unsafe extern "system" {
    fn EndTask(window: HWND, shutdown: BOOL, force: BOOL) -> BOOL;
}

#[derive(Debug, Error)]
pub enum ActivationError {
    #[error("window identity {0:?} cannot be represented as an HWND")]
    InvalidWindowId(WindowId),
    #[error("window {0:?} no longer exists")]
    MissingWindow(WindowId),
    #[error("window {key:?} now belongs to process {actual_process_id}")]
    IdentityMismatch {
        key: TrackedWindowKey,
        actual_process_id: u32,
    },
    #[error("window {0:?} is no longer the tracker-published incarnation")]
    RetiredWindow(TrackedWindowKey),
    #[error("Windows could not deliver the close request to {window:?}: {source}")]
    CloseDelivery {
        window: TrackedWindowKey,
        #[source]
        source: windows::core::Error,
    },
    #[error("Windows refused to force close {0:?}")]
    ForceCloseDenied(WindowId),
    #[error("the force-close worker is busy or unavailable; try again")]
    ForceCloseBusy,
    #[error("could not start the force-close worker: {0}")]
    ForceCloseWorker(#[source] std::io::Error),
    #[error("Windows denied foreground activation for {0:?}")]
    ForegroundDenied(WindowId),
    #[error("Windows refused the {operation} request for {window:?}")]
    PresentationDenied {
        window: TrackedWindowKey,
        operation: &'static str,
    },
    #[error("the dock item has an empty launch target")]
    EmptyLaunchTarget,
    #[error("shell launch targets and arguments must not contain NUL characters")]
    InvalidLaunchText,
    #[error("the launch target's environment variables could not be expanded")]
    EnvironmentExpansion,
    #[error("the application location no longer exists: {0}")]
    MissingApplicationLocation(String),
    #[error("Windows could not shell-launch {target}: {source}")]
    Launch {
        target: String,
        #[source]
        source: NativeError,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivationCompletion {
    Completed,
    /// Windows accepted an asynchronous request; the tracker observes completion.
    Requested,
}

pub fn foreground_window() -> Option<WindowId> {
    let window = unsafe { GetForegroundWindow() };
    let address = window.0.addr();
    if address == 0 {
        None
    } else {
        u64::try_from(address).ok().map(WindowId::new)
    }
}

pub fn execute_activation(
    decision: ActivationDecision<TrackedWindowKey>,
    item: &DockItem,
) -> Result<ActivationCompletion, ActivationError> {
    match decision {
        ActivationDecision::Launch => {
            launch(item).map(|()| ActivationCompletion::Completed)
        }
        ActivationDecision::Minimize(window) => measure_activation(|| minimize(window)),
        ActivationDecision::Focus(window) => measure_activation(|| focus(window)),
    }
}

fn minimize(window: TrackedWindowKey) -> Result<ActivationCompletion, ActivationError> {
    let existing = existing_window(window)?;
    let requested = unsafe { ShowWindowAsync(existing.hwnd, SW_MINIMIZE) }.as_bool();
    ensure_current(window)?;
    if requested {
        Ok(ActivationCompletion::Requested)
    } else {
        Err(ActivationError::PresentationDenied {
            window,
            operation: "minimize",
        })
    }
}

fn focus(window: TrackedWindowKey) -> Result<ActivationCompletion, ActivationError> {
    let existing = existing_window(window)?;
    let restoring = unsafe { IsIconic(existing.hwnd) }.as_bool();
    if restoring && !unsafe { ShowWindowAsync(existing.hwnd, SW_RESTORE) }.as_bool() {
        ensure_current(window)?;
        return Err(ActivationError::PresentationDenied {
            window,
            operation: "restore",
        });
    }
    ensure_current(window)?;
    let existing = existing_window(window)?;
    let claim = activate_exact_window(existing.hwnd);
    ensure_current(window)?;
    match claim {
        FocusClaim::Owned if !restoring => Ok(ActivationCompletion::Completed),
        FocusClaim::Owned | FocusClaim::Requested => Ok(ActivationCompletion::Requested),
        FocusClaim::Denied => Err(ActivationError::ForegroundDenied(window.id)),
    }
}

pub fn focus_window(
    window: TrackedWindowKey,
) -> Result<ActivationCompletion, ActivationError> {
    measure_activation(|| focus(window))
}

pub fn switch_window(
    window: TrackedWindowKey,
) -> Result<ActivationCompletion, ActivationError> {
    focus_window(window)
}

pub fn request_window_close(window: TrackedWindowKey) -> Result<(), ActivationError> {
    measure_activation(|| request_window_close_inner(window))
}

fn request_window_close_inner(window: TrackedWindowKey) -> Result<(), ActivationError> {
    let existing = existing_window(window)?;
    let posted = unsafe {
        PostMessageW(
            Some(existing.hwnd),
            WM_SYSCOMMAND,
            WPARAM(SC_CLOSE as usize),
            LPARAM(0),
        )
    };
    match posted {
        Ok(()) => ensure_current(window),
        Err(source) => classify_close_delivery(window, source, ensure_current(window)),
    }
}

pub fn force_window_close(
    window: TrackedWindowKey,
) -> Result<ActivationCompletion, ActivationError> {
    measure_activation(|| force_close::request(window))
}

fn force_window_close_inner(window: TrackedWindowKey) -> Result<(), ActivationError> {
    let existing = existing_window(window)?;
    // `existing_window` established this HWND is a current top-level window identity.
    let ended =
        unsafe { EndTask(existing.hwnd, BOOL::from(false), BOOL::from(true)) }.as_bool();
    if ended {
        return ensure_current(window);
    }
    ensure_current(window)?;
    Err(ActivationError::ForceCloseDenied(window.id))
}

struct ExistingWindow {
    hwnd: HWND,
}

fn existing_window(key: TrackedWindowKey) -> Result<ExistingWindow, ActivationError> {
    if !crate::window_tracker::is_current_tracked_window(key) {
        crate::window_tracker::report_stale_target(key);
        return Err(ActivationError::RetiredWindow(key));
    }
    let hwnd = hwnd_from_id(key.id)?;
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        crate::window_tracker::report_stale_target(key);
        return Err(ActivationError::MissingWindow(key.id));
    }
    let mut process_id = 0;
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(
            hwnd,
            Some(&raw mut process_id),
        )
    };
    if process_id != key.process_id {
        crate::window_tracker::report_stale_target(key);
        return Err(ActivationError::IdentityMismatch {
            key,
            actual_process_id: process_id,
        });
    }
    Ok(ExistingWindow { hwnd })
}

fn ensure_current(key: TrackedWindowKey) -> Result<(), ActivationError> {
    existing_window(key).map(|_| ())
}

fn classify_close_delivery(
    window: TrackedWindowKey,
    source: windows::core::Error,
    revalidation: Result<(), ActivationError>,
) -> Result<(), ActivationError> {
    revalidation?;
    Err(ActivationError::CloseDelivery { window, source })
}

fn hwnd_from_id(window: WindowId) -> Result<HWND, ActivationError> {
    let address = usize::try_from(window.get())
        .map_err(|_| ActivationError::InvalidWindowId(window))?;
    if address == 0 {
        return Err(ActivationError::InvalidWindowId(window));
    }

    Ok(HWND(ptr::with_exposed_provenance_mut::<c_void>(address)))
}

fn launch(item: &DockItem) -> Result<(), ActivationError> {
    launch_target(&item.launch_target, item.arguments.as_deref())
}

pub fn launch_target(target: &str, arguments: Option<&str>) -> Result<(), ActivationError> {
    measure_activation(|| launch_target_inner(target, arguments))
}

fn launch_target_inner(
    target: &str,
    arguments: Option<&str>,
) -> Result<(), ActivationError> {
    let request = LaunchRequest::new(target, arguments)?;
    let file = wide_null(&request.target);
    let parameters = request.arguments.as_deref().map(wide_null);
    let mut execute = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>())
            .expect("SHELLEXECUTEINFOW size fits u32"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: parameters
            .as_ref()
            .map_or_else(PCWSTR::null, |value| PCWSTR(value.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..SHELLEXECUTEINFOW::default()
    };

    unsafe { ShellExecuteExW(&raw mut execute) }.map_err(|source| ActivationError::Launch {
        target: request.target,
        source: source.into(),
    })
}

pub fn reveal_in_file_explorer(path: &Path) -> Result<(), ActivationError> {
    if !path.is_file() {
        return Err(ActivationError::MissingApplicationLocation(
            path.to_string_lossy().into_owned(),
        ));
    }
    let arguments = format!(r#"/select,"{}""#, path.to_string_lossy());
    launch_target("explorer.exe", Some(&arguments))
}

#[derive(Debug, Eq, PartialEq)]
struct LaunchRequest {
    target: String,
    arguments: Option<String>,
}

impl LaunchRequest {
    fn new(target: &str, arguments: Option<&str>) -> Result<Self, ActivationError> {
        if target.contains('\0') || arguments.is_some_and(|value| value.contains('\0')) {
            return Err(ActivationError::InvalidLaunchText);
        }
        if target.trim().is_empty() {
            return Err(ActivationError::EmptyLaunchTarget);
        }

        let target = expand_environment_variables(target)
            .ok_or(ActivationError::EnvironmentExpansion)?;
        if target.trim().is_empty() {
            return Err(ActivationError::EmptyLaunchTarget);
        }
        Ok(Self {
            target,
            arguments: arguments.map(str::to_owned),
        })
    }
}

fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

fn measure_activation<T>(
    operation: impl FnOnce() -> Result<T, ActivationError>,
) -> Result<T, ActivationError> {
    let started = Instant::now();
    let result = operation();
    crate::responsiveness::METRICS.record_activation(started.elapsed());
    result
}

#[cfg(test)]
mod tests {
    use super::{ActivationError, LaunchRequest};

    #[test]
    fn embedded_nul_cannot_truncate_a_shell_launch_target() {
        assert!(matches!(
            LaunchRequest::new("app.exe\0other.exe", None),
            Err(ActivationError::InvalidLaunchText)
        ));
    }

    #[test]
    fn embedded_nul_cannot_truncate_shell_launch_arguments() {
        assert!(matches!(
            LaunchRequest::new("app.exe", Some("--profile A\0--profile B")),
            Err(ActivationError::InvalidLaunchText)
        ));
    }
}
