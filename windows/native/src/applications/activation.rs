use std::ffi::c_void;
use std::path::Path;
use std::ptr;
use std::time::Instant;

use lotus_core::activation::ActivationDecision;
use lotus_core::dock::DockItem;
use lotus_core::window::{TrackedWindowKey, WindowId};
use thiserror::Error;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetForegroundWindow, GetWindowLongPtrW, IsIconic, IsWindow, IsWindowVisible,
    PostMessageW, SC_CLOSE, SC_MINIMIZE, SW_SHOWNORMAL, WM_SYSCOMMAND, WS_MINIMIZEBOX,
};
use windows::core::{BOOL, PCWSTR};

use super::launch::expand_environment_variables;
use crate::NativeError;
use crate::window::interaction::{FocusClaim, activate_exact_window};

mod force_close;
pub(crate) mod packaged;
mod restore;
mod shell_launch;

pub use force_close::ForceCloseFailure;
pub use shell_launch::{LaunchCompletion, LaunchTicket};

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
    #[error("the force-close worker stopped before completing the request")]
    ForceCloseWorkerStopped,
    #[error("the shell-launch worker is busy or unavailable; try again")]
    LaunchBusy,
    #[error("could not start the shell-launch worker: {0}")]
    LaunchWorker(#[source] std::io::Error),
    #[error("the shell-launch worker stopped before completing the request")]
    LaunchWorkerStopped,
    #[error("Windows denied foreground activation for {0:?}")]
    ForegroundDenied(WindowId),
    #[error("Windows could not deliver the minimize request to {window:?}: {source}")]
    MinimizeDelivery {
        window: TrackedWindowKey,
        #[source]
        source: windows::core::Error,
    },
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
    /// A request was issued; native observation or a completion reports its result.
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

/// Return a dialog owner only while the requested process owns the foreground.
pub fn foreground_owner(process_id: u32) -> Option<crate::WindowHandle> {
    let window = unsafe { GetForegroundWindow() };
    let mut actual_process = 0;
    if window.0.is_null()
        || unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(
                window,
                Some(&raw mut actual_process),
            )
        } == 0
        || actual_process != process_id
    {
        return None;
    }
    Some(crate::WindowHandle::from_raw(window))
}

/// Associate a foreground dialog with its own task button only for app clicks.
/// Explicit window picks always preserve the exact HWND.
#[must_use]
pub fn task_foreground(item: &DockItem, foreground: Option<WindowId>) -> Option<WindowId> {
    let id = foreground?;
    if let [only] = item.windows.as_slice()
        && !can_minimize(existing_window(only.key()).ok()?.hwnd)
    {
        return None;
    }
    if item.windows.iter().any(|window| window.id == id) {
        return Some(id);
    }
    let active = hwnd_from_id(id).ok()?;
    item.windows
        .iter()
        .find(|window| restore::application_popup(window.key()) == Some(active))
        .map(|window| window.id)
}

pub fn execute_activation(
    decision: ActivationDecision<TrackedWindowKey>,
    item: &DockItem,
) -> Result<ActivationCompletion, ActivationError> {
    match decision {
        ActivationDecision::Launch => launch(item).map(|_| ActivationCompletion::Requested),
        ActivationDecision::Minimize(window) => measure_activation(|| minimize(window)),
        ActivationDecision::Focus(window) => {
            measure_activation(|| focus(window, restore::Target::Application))
        }
    }
}

fn minimize(window: TrackedWindowKey) -> Result<ActivationCompletion, ActivationError> {
    let existing = existing_window(window)?;
    restore::cancel();
    if !can_minimize(existing.hwnd) {
        return Err(ActivationError::PresentationDenied {
            window,
            operation: "minimize",
        });
    }
    ensure_current(window)?;
    // Match the taskbar's classic click path. Let the app handle its own
    // minimize command, including apps that hide to the notification area.
    let posted = unsafe {
        PostMessageW(
            Some(existing.hwnd),
            WM_SYSCOMMAND,
            WPARAM(SC_MINIMIZE as usize),
            LPARAM(0),
        )
    };
    ensure_current(window)?;
    posted.map_err(|source| ActivationError::MinimizeDelivery { window, source })?;
    restore::observe_minimize(window);
    Ok(ActivationCompletion::Requested)
}

fn can_minimize(hwnd: HWND) -> bool {
    // A modal owner must yield to its dialog. Do not minimize it behind the
    // dialog or treat a non-minimizable task as a failed restore.
    unsafe {
        IsWindowVisible(hwnd).as_bool()
            && windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
            && GetWindowLongPtrW(hwnd, GWL_STYLE).cast_unsigned()
                & WS_MINIMIZEBOX.0 as usize
                != 0
    }
}

fn focus(
    window: TrackedWindowKey,
    target: restore::Target,
) -> Result<ActivationCompletion, ActivationError> {
    let existing = existing_window(window)?;
    restore::cancel();
    if unsafe { IsIconic(existing.hwnd) }.as_bool() {
        return restore::switch(window, target);
    }
    focus_visible(window, target)
}

fn focus_visible(
    window: TrackedWindowKey,
    target: restore::Target,
) -> Result<ActivationCompletion, ActivationError> {
    let claim = restore::activate(window, target)?;
    match claim {
        FocusClaim::Owned => Ok(ActivationCompletion::Completed),
        FocusClaim::Requested => Ok(ActivationCompletion::Requested),
        FocusClaim::Denied => Err(ActivationError::ForegroundDenied(window.id)),
    }
}

pub fn focus_window(
    window: TrackedWindowKey,
) -> Result<ActivationCompletion, ActivationError> {
    measure_activation(|| focus(window, restore::Target::Exact))
}

pub fn switch_window(
    window: TrackedWindowKey,
) -> Result<ActivationCompletion, ActivationError> {
    // Alt+Tab commits a task switch even when the selected window isn't
    // minimized. The nonactivating switcher may never receive foreground input.
    measure_activation(|| {
        let existing = existing_window(window)?;
        restore::cancel();
        if unsafe {
            GetForegroundWindow() == existing.hwnd && !IsIconic(existing.hwnd).as_bool()
        } {
            return Ok(ActivationCompletion::Completed);
        }
        restore::switch(window, restore::Target::Exact)
    })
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
    let Some(expected_thread) =
        crate::applications::window_tracker::tracked_window_thread(key)
    else {
        crate::applications::window_tracker::report_stale_target(key);
        return Err(ActivationError::RetiredWindow(key));
    };
    let hwnd = hwnd_from_id(key.id)?;
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        crate::applications::window_tracker::report_stale_target(key);
        return Err(ActivationError::MissingWindow(key.id));
    }
    let mut process_id = 0;
    let thread = unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(
            hwnd,
            Some(&raw mut process_id),
        )
    };
    if process_id != key.process_id {
        crate::applications::window_tracker::report_stale_target(key);
        return Err(ActivationError::IdentityMismatch {
            key,
            actual_process_id: process_id,
        });
    }
    // A recycled HWND can already belong to another UI thread of the same
    // process before the tracker has consumed its destroy/create events.
    if thread != expected_thread {
        crate::applications::window_tracker::report_stale_target(key);
        return Err(ActivationError::RetiredWindow(key));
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

fn launch(item: &DockItem) -> Result<LaunchTicket, ActivationError> {
    let command = item
        .launch
        .as_ref()
        .ok_or(ActivationError::EmptyLaunchTarget)?;
    launch_target(&command.target, command.arguments.as_deref())
}

/// Starts a bounded shell launch; poll completions before treating it as successful.
pub fn launch_target(
    target: &str,
    arguments: Option<&str>,
) -> Result<LaunchTicket, ActivationError> {
    measure_activation(|| shell_launch::request(LaunchRequest::new(target, arguments)?))
}

pub fn take_launch_completions() -> Vec<LaunchCompletion> {
    shell_launch::take_completions()
}

pub fn activation_requests_pending() -> bool {
    restore::pending() || shell_launch::pending() || force_close::pending()
}

pub use restore::poll_restore;

pub fn take_force_close_failures() -> Vec<ForceCloseFailure> {
    force_close::take_failures()
}

/// Only for dedicated sign-in workers. Native activation may block.
pub(crate) fn launch_startup(
    target: &str,
    arguments: Option<&str>,
) -> Result<(), ActivationError> {
    // Run has already been expanded and validated. A Startup folder entry is a
    // literal filename, including any percent signs. Let the shell open the link
    // itself so it keeps its own arguments, working directory and show command.
    let request = LaunchRequest::literal(target, arguments)?;
    let _apartment = request.enter_apartment()?;
    shell_execute(request, None)
}

fn launch_request(request: LaunchRequest) -> Result<(), ActivationError> {
    // Shell handlers can require an STA. Complete their work before its teardown;
    // this thread has no COM objects to service while waiting for the next job.
    let _apartment = request.enter_apartment()?;
    let alias = request
        .arguments
        .is_none()
        .then(|| request.target.strip_prefix(r"shell:AppsFolder\"))
        .flatten()
        .filter(|_| {
            crate::desktop::host::Supervisor::inherited()
                .is_some_and(|s| s.active_sign_in())
        })
        .and_then(packaged::application_alias);
    shell_execute(request, alias.as_deref())
}

fn shell_execute(
    request: LaunchRequest,
    alias: Option<&str>,
) -> Result<(), ActivationError> {
    let file = wide_null(alias.unwrap_or(&request.target));
    let parameters = request.arguments.as_deref().map(wide_null);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>())
            .expect("SHELLEXECUTEINFOW size fits u32"),
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: parameters
            .as_ref()
            .map_or_else(PCWSTR::null, |value| PCWSTR(value.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..SHELLEXECUTEINFOW::default()
    };

    unsafe { ShellExecuteExW(&raw mut info) }.map_err(|source| ActivationError::Launch {
        target: request.target,
        source: source.into(),
    })
}

pub fn reveal_in_file_explorer(path: &Path) -> Result<LaunchTicket, ActivationError> {
    if !path.is_file() {
        return Err(ActivationError::MissingApplicationLocation(
            path.to_string_lossy().into_owned(),
        ));
    }
    let arguments = format!(r#"/select,"{}""#, path.to_string_lossy());
    launch_target("explorer.exe", Some(&arguments))
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct LaunchRequest {
    target: String,
    arguments: Option<String>,
}

impl LaunchRequest {
    fn new(target: &str, arguments: Option<&str>) -> Result<Self, ActivationError> {
        let mut request = Self::literal(target, arguments)?;
        request.target = expand_environment_variables(target)
            .ok_or(ActivationError::EnvironmentExpansion)?;
        if request.target.trim().is_empty() {
            return Err(ActivationError::EmptyLaunchTarget);
        }
        Ok(request)
    }

    fn literal(target: &str, arguments: Option<&str>) -> Result<Self, ActivationError> {
        if target.contains('\0') || arguments.is_some_and(|value| value.contains('\0')) {
            return Err(ActivationError::InvalidLaunchText);
        }
        if target.trim().is_empty() {
            return Err(ActivationError::EmptyLaunchTarget);
        }

        Ok(Self {
            target: target.to_owned(),
            arguments: arguments.map(str::to_owned),
        })
    }

    fn enter_apartment(
        &self,
    ) -> Result<crate::com::SingleThreadedApartment, ActivationError> {
        crate::com::SingleThreadedApartment::enter().map_err(|source| {
            ActivationError::Launch {
                target: self.target.clone(),
                source,
            }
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
    crate::diagnostics::responsiveness::METRICS.record_activation(started.elapsed());
    result
}
