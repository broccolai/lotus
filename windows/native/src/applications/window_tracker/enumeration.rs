use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::path::PathBuf;

use lotus_core::application::WindowApplicationFacts;
use lotus_core::window::{WindowId, WindowInfo};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GA_ROOT, GW_OWNER, GWL_EXSTYLE, GetAncestor, GetClassNameW,
    GetPropW, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, Result as WindowsResult, s, w};

use crate::diagnostics::responsiveness::METRICS;
const IMAGE_PATH_CAPACITY: usize = 32_768;
const CLASS_NAME_CAPACITY: usize = 128;

pub(super) struct ObservedWindow {
    pub info: WindowInfo,
    pub origin: WindowOrigin,
    pub observed_at: u64,
}

#[derive(Clone, Copy)]
pub(super) struct WindowOrigin {
    pub process_creation_time: u64,
    pub thread_id: u32,
    pub hosted_content: Option<(WindowId, u32)>,
}

pub(super) fn enumerate_windows(
    own_process_id: u32,
    process_cache: &mut ProcessMetadataCache,
) -> WindowsResult<Vec<ObservedWindow>> {
    let mut state = EnumerationState {
        own_process_id,
        windows: Vec::new(),
        replacements: Vec::new(),
        process_cache,
        observed_processes: HashSet::new(),
    };
    unsafe { EnumWindows(Some(visit_window), pointer_lparam(&raw mut state))? };
    // Both HWNDs can be visible during replacement. Prefer the direct
    // observation regardless of enumeration order.
    for replacement in state.replacements {
        if !state
            .windows
            .iter()
            .any(|window| window.info.id == replacement.info.id)
        {
            state.windows.push(replacement);
        }
    }
    unsafe { &mut *state.process_cache }.retain_processes(&state.observed_processes);
    Ok(state.windows)
}
struct EnumerationState {
    own_process_id: u32,
    windows: Vec<ObservedWindow>,
    replacements: Vec<ObservedWindow>,
    process_cache: *mut ProcessMetadataCache,
    observed_processes: HashSet<u32>,
}
unsafe extern "system" fn visit_window(hwnd: HWND, state: LPARAM) -> BOOL {
    // EnumWindows invokes this callback synchronously, preserving the unique state borrow.
    let state = unsafe { &mut *(state.0 as *mut EnumerationState) };
    let process_cache = unsafe { &mut *state.process_cache };
    if let Some(window) = window_info(
        hwnd,
        state.own_process_id,
        process_cache,
        &mut state.observed_processes,
    ) {
        if Some(window.info.id) == window_id(hwnd) {
            state.windows.push(window);
        } else {
            state.replacements.push(window);
        }
    }
    BOOL(1)
}
pub(super) fn window_info(
    visible: HWND,
    own_process_id: u32,
    process_cache: &mut ProcessMetadataCache,
    observed_processes: &mut HashSet<u32>,
) -> Option<ObservedWindow> {
    let hwnd = match visible_window(visible)? {
        WindowKind::Application => visible,
        WindowKind::Ghost => {
            // Only visibility comes from the proxy. Preserve the original
            // task's membership, title, process identity and action target.
            let original = ghost_original(visible)?;
            if eligible_window(original)? != WindowKind::Application {
                return None;
            }
            original
        }
    };
    // A destroy during enumeration must not look older than the window we saw.
    let observed_at = unsafe { GetTickCount64() };
    let mut process_id = 0;
    let thread_id = unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut process_id)) };
    if thread_id == 0 || process_id == 0 || process_id == own_process_id {
        return None;
    }
    let process = if observed_processes.contains(&process_id) {
        process_cache.cached(process_id)?
    } else {
        let process = process_cache.metadata(process_id)?;
        observed_processes.insert(process_id);
        process
    };
    let id = window_id(hwnd)?;
    let application_facts = WindowApplicationFacts {
        process_app_user_model_id: process.app_user_model_id.clone(),
        ..WindowApplicationFacts::default()
    };
    let info = WindowInfo {
        id,
        process_id,
        incarnation: 0,
        taskbar_suppressed: taskbar_suppressed(hwnd),
        display_origin: crate::WindowHandle::from_raw(visible).display_origin(),
        title: window_title(hwnd),
        executable_path: process.executable_path.clone(),
        application_facts,
    };
    let origin = WindowOrigin {
        process_creation_time: process.creation_time,
        thread_id,
        hosted_content: hosted_content(hwnd, &info),
    };
    // Metadata and taskbar properties must belong to the same live owner.
    let mut current_pid = 0;
    if unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut current_pid)) } != thread_id
        || current_pid != process_id
        || (visible != hwnd && ghost_original(visible) != Some(hwnd))
    {
        return None;
    }
    Some(ObservedWindow {
        info,
        origin,
        observed_at,
    })
}

pub(crate) fn taskbar_suppressed(hwnd: HWND) -> bool {
    // CTaskBand tests the low DWORD of the property.
    unsafe { GetPropW(hwnd, w!("ITaskList_Deleted")) }.0.addr() & 0xffff_ffff != 0
}

fn hosted_content(frame: HWND, info: &WindowInfo) -> Option<(WindowId, u32)> {
    if !info
        .executable_name()?
        .as_os_str()
        .eq_ignore_ascii_case("ApplicationFrameHost.exe")
    {
        return None;
    }
    // The frame remains the activation target. A new cross-process CoreWindow
    // identifies a new hosted view even if the frame itself never disappeared.
    let child =
        unsafe { FindWindowExW(Some(frame), None, w!("Windows.UI.Core.CoreWindow"), None) }
            .ok()?;
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(child, Some(&raw mut process_id)) };
    (process_id != 0 && process_id != info.process_id)
        .then_some((window_id(child)?, process_id))
}

#[derive(Default)]
pub(super) struct ProcessMetadataCache {
    entries: HashMap<u32, ProcessMetadata>,
}

struct ProcessMetadata {
    creation_time: u64,
    executable_path: PathBuf,
    app_user_model_id: Option<String>,
}

impl ProcessMetadataCache {
    fn cached(&self, process_id: u32) -> Option<&ProcessMetadata> {
        self.entries.get(&process_id)
    }

    fn metadata(&mut self, process_id: u32) -> Option<&ProcessMetadata> {
        let process = open_process(process_id)?;
        let creation_time = process_creation_time(process.get())?;
        let current = self
            .entries
            .get(&process_id)
            .is_some_and(|entry| entry.creation_time == creation_time);
        METRICS.record_process_metadata(current);
        if !current {
            let executable_path = process_image_path_from_handle(process.get())?;
            let app_user_model_id = process_application_id(process.get());
            self.entries.insert(
                process_id,
                ProcessMetadata {
                    creation_time,
                    executable_path,
                    app_user_model_id,
                },
            );
        }

        self.entries.get(&process_id)
    }

    fn retain_processes(&mut self, observed: &HashSet<u32>) {
        self.entries
            .retain(|process_id, _| observed.contains(process_id));
    }
}
pub(super) fn should_include_window(hwnd: HWND) -> bool {
    visible_window(hwnd).is_some()
}

#[derive(PartialEq, Eq)]
enum WindowKind {
    Application,
    Ghost,
}

fn visible_window(hwnd: HWND) -> Option<WindowKind> {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return None;
    }
    eligible_window(hwnd)
}

fn eligible_window(hwnd: HWND) -> Option<WindowKind> {
    classify_window(hwnd, false)
}

// Owned playback windows can cover a monitor without owning a taskbar button.
pub(super) fn foreground_candidate(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd) }.as_bool() && classify_window(hwnd, true).is_some()
}

fn classify_window(hwnd: HWND, allow_owned: bool) -> Option<WindowKind> {
    let (root, has_owner, extended_style) = unsafe {
        (
            GetAncestor(hwnd, GA_ROOT),
            GetWindow(hwnd, GW_OWNER).is_ok(),
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE).cast_unsigned(),
        )
    };
    let tool_window = usize::try_from(WS_EX_TOOLWINDOW.0).unwrap_or_default();
    let app_window = usize::try_from(WS_EX_APPWINDOW.0).unwrap_or_default();
    let is_tool_window = extended_style & tool_window != 0;
    let is_app_window = extended_style & app_window != 0;
    // Taskbar.dll's ShouldAddWindowToTrayHelper checks the tool bit even
    // when APPWINDOW lets an owned window qualify for its own button.
    if root != hwnd || is_tool_window || (has_owner && !is_app_window && !allow_owned) {
        return None;
    }
    let class = window_class(hwnd);
    if excluded_window_class(&class) {
        return None;
    }
    let mut cloaked = 0_u32;
    if unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast::<c_void>(),
            u32_size::<u32>(),
        )
    }
    .is_ok()
        && cloaked != 0
    {
        return None;
    }
    Some(if class == "Ghost" {
        WindowKind::Ghost
    } else {
        WindowKind::Application
    })
}

pub(super) fn ghost_event_target(id: WindowId) -> Option<(HWND, WindowId)> {
    let ghost = super::foreground::hwnd_from_window_id(id)?;
    if window_class(ghost) != "Ghost" {
        return None;
    }
    Some((ghost, window_id(ghost_original(ghost)?)?))
}

fn ghost_original(ghost: HWND) -> Option<HWND> {
    // Optional USER32 exports. Never infer a pairing from titles or PIDs.
    type MapWindow = unsafe extern "system" fn(HWND) -> HWND;
    unsafe {
        let module = GetModuleHandleW(w!("user32.dll")).ok()?;
        let original_for: MapWindow =
            std::mem::transmute(GetProcAddress(module, s!("HungWindowFromGhostWindow"))?);
        let ghost_for: MapWindow =
            std::mem::transmute(GetProcAddress(module, s!("GhostWindowFromHungWindow"))?);
        let original = original_for(ghost);
        (!original.0.is_null() && original != ghost && ghost_for(original) == ghost)
            .then_some(original)
    }
}

fn excluded_window_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "Lotus.DesktopHost"
            | "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "XamlExplorerHostIslandWindow"
            // The embedded Windows Application Manager owns these infrastructure
            // windows in the supervisor, outside the dock's own PID filter.
            | "ApplicationManager_DesktopShellWindow"
            | "ApplicationManager_ImmersiveShellWindow"
            // Windows creates these visible helper windows in the focused
            // process on a secondary desktop. They are not application tasks.
            | "UAC_InputIndicatorOverlayWnd"
            | "UAC Input Indicator"
    )
}
fn window_title(hwnd: HWND) -> String {
    let length = unsafe { GetWindowTextLengthW(hwnd) };
    let mut buffer = vec![
        0_u16;
        usize::try_from(length.max(0))
            .unwrap_or_default()
            .saturating_add(1)
    ];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..usize::try_from(copied.max(0)).unwrap_or_default()])
}
fn window_class(hwnd: HWND) -> String {
    let mut buffer = [0_u16; CLASS_NAME_CAPACITY];
    let copied = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..usize::try_from(copied.max(0)).unwrap_or_default()])
}
fn window_id(hwnd: HWND) -> Option<WindowId> {
    (!hwnd.0.is_null())
        .then(|| u64::try_from(hwnd.0.addr()).ok())
        .flatten()
        .map(WindowId::new)
}
pub(crate) fn process_image_path(process_id: u32) -> Option<PathBuf> {
    let process = open_process(process_id)?;
    process_image_path_from_handle(process.get())
}

fn open_process(process_id: u32) -> Option<OwnedHandle> {
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) }
        .ok()
        .map(OwnedHandle)
}

fn process_image_path_from_handle(process: HANDLE) -> Option<PathBuf> {
    let mut buffer = vec![0_u16; IMAGE_PATH_CAPACITY];
    let mut length = u32::try_from(buffer.len()).ok()?;
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buffer.as_mut_ptr()),
            &raw mut length,
        )
    }
    .ok()?;
    buffer.truncate(usize::try_from(length).ok()?);
    Some(PathBuf::from(String::from_utf16_lossy(&buffer)))
}

fn process_application_id(process: HANDLE) -> Option<String> {
    let mut buffer = vec![0_u16; 512];
    let mut length = u32::try_from(buffer.len()).ok()?;
    let result = unsafe {
        GetApplicationUserModelId(
            process,
            &raw mut length,
            Some(windows::core::PWSTR(buffer.as_mut_ptr())),
        )
    };
    if result.0 != 0 || length == 0 {
        return None;
    }
    let text_length = usize::try_from(length.saturating_sub(1)).ok()?;
    Some(String::from_utf16_lossy(&buffer[..text_length]))
}

fn process_creation_time(process: HANDLE) -> Option<u64> {
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        GetProcessTimes(
            process,
            &raw mut creation,
            &raw mut exit,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .ok()?;
    Some((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}
struct OwnedHandle(HANDLE);
impl OwnedHandle {
    fn get(&self) -> HANDLE {
        self.0
    }
}
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
#[allow(
    clippy::cast_possible_wrap,
    reason = "Win32 LPARAM intentionally transports an in-process pointer-sized value"
)]
fn pointer_lparam<T>(pointer: *mut T) -> LPARAM {
    LPARAM(pointer.addr() as isize)
}
#[allow(
    clippy::cast_possible_truncation,
    reason = "Win32 ABI scalar sizes are fixed and far below u32::MAX"
)]
const fn u32_size<T>() -> u32 {
    size_of::<T>() as u32
}
