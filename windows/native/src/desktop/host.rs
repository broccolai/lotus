//! The standalone desktop stays responsive independently of the dock process.
mod background;
mod controller;
mod desktop_view;
mod view_process;
pub use view_process::run_desktop_view;
mod material;
mod native_trial;
#[cfg(debug_assertions)]
pub use native_trial::check_native_snap;
mod verified;
pub use controller::NativeController;
pub use native_trial::{check_native_services, verify_daily_services, verify_native_trial};
mod menu;
mod policy;
pub mod setup;
mod startup;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

pub use background::{Action, DesktopChange, DesktopHost, DesktopMode};
pub use material::run_material_helper;
pub use menu::show_desktop_menu;
pub use policy::SessionProbe;
pub use startup::launch_startup_apps;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetPropW, GetSystemMetrics, GetWindowThreadProcessId,
    PostMessageW, SM_SHUTTINGDOWN, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW,
    SetPropW, WM_APP, WM_CANCELMODE, WM_CLOSE, WM_NULL,
};
use windows::core::{PCWSTR, w};

use crate::{NativeError, WindowHandle};

const CLASS: PCWSTR = w!("Lotus.DesktopHost");
const RESPONSIVE_DOCK: PCWSTR = w!("Lotus.Standalone.ResponsiveDock");
const READY: PCWSTR = w!("Lotus.Standalone.Ready");
const RESTART: u32 = WM_APP + 52;
const FIRST_FRAME: u32 = WM_APP + 60;

/// The folder predates daily sign-in. Keep the live profile and its launch
/// permission together across upgrades, including upgrades from the trial.
pub fn profile_directory() -> Option<std::path::PathBuf> {
    Some(
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join(r"Lotus\standalone-lab"),
    )
}

pub(super) fn dock_monitor_changed() {
    if let Some(window) = host()
        && unsafe { GetPropW(window, RESPONSIVE_DOCK) }.0.addr()
            == std::process::id() as usize
    {
        desktop_view::dock_changed(window);
    }
}

fn host() -> Option<HWND> {
    unsafe { FindWindowW(CLASS, PCWSTR::null()) }.ok()
}

/// The child owns exactly one primary tray receiver and no secondary taskbars.
/// Check beyond that receiver in case Explorer starts behind it in the Z order.
pub fn another_desktop(dock_pid: u32) -> bool {
    competing_desktop() || another_tray(dock_pid)
}

fn another_tray(dock_pid: u32) -> bool {
    if unsafe { FindWindowW(w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) }.is_ok() {
        return true;
    }
    let Ok(first) = (unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }) else {
        return false;
    };
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(first, Some(&raw mut owner)) };
    (owner != 0 && owner != dock_pid)
        || unsafe { FindWindowExW(None, Some(first), w!("Shell_TrayWnd"), PCWSTR::null()) }
            .is_ok()
}

// Absolute presence matters for launch and recovery. Only the supervisor
// and its verified children may treat this trial's desktop as their own.
pub(super) fn competing_desktop() -> bool {
    let shell = unsafe { windows::Win32::UI::WindowsAndMessaging::GetShellWindow() };
    if shell.is_invalid() {
        return false;
    }
    let Some(background) = host() else {
        return true;
    };
    let mut pid = 0;
    let mut owner = 0;
    unsafe {
        GetWindowThreadProcessId(shell, Some(&raw mut pid));
        GetWindowThreadProcessId(background, Some(&raw mut owner));
    }
    if pid == 0 || owner == 0 || (pid != owner && !view_process::owns(background, pid)) {
        return true;
    }
    owner != std::process::id()
        && !Supervisor::inherited()
            .is_some_and(|parent| parent.sign_in && parent.pid == owner)
}

pub(super) fn desktop_present() -> bool {
    !unsafe { windows::Win32::UI::WindowsAndMessaging::GetShellWindow() }.is_invalid()
}

const SUPERVISOR: &str = "LOTUS_STANDALONE_SUPERVISOR";
const SIGN_IN: &str = "LOTUS_STANDALONE_SIGN_IN";

pub fn attach(command: &mut std::process::Command, rehearsal: bool) {
    command
        .env(SUPERVISOR, std::process::id().to_string())
        .env("LOTUS_SUPERVISOR_VERSION", env!("CARGO_PKG_VERSION"))
        .env_remove(SIGN_IN);
    if !rehearsal {
        command.env(SIGN_IN, "1");
    }
}

/// The launcher and dock watch each other. Standalone debug launches have no parent.
pub struct Supervisor {
    pid: u32,
    last_check: Option<std::time::Instant>,
    process: Option<OwnedHandle>,
    sign_in: bool,
}

impl Supervisor {
    pub fn inherited() -> Option<Self> {
        Some(Self {
            pid: std::env::var(SUPERVISOR).ok()?.parse().ok()?,
            last_check: None,
            process: None,
            sign_in: std::env::var_os(SIGN_IN).as_deref()
                == Some(std::ffi::OsStr::new("1")),
        })
    }

    fn window(&self) -> Option<HWND> {
        host().filter(|&window| {
            let mut owner = 0;
            unsafe { GetWindowThreadProcessId(window, Some(&raw mut owner)) };
            owner == self.pid
        })
    }

    pub fn lost(&mut self) -> bool {
        if self
            .last_check
            .is_some_and(|last| last.elapsed() < std::time::Duration::from_secs(1))
        {
            return false;
        }
        let attached = self.window().is_some();
        if self.last_check.is_none() && attached {
            use windows::Win32::System::Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            };
            // Hold the original supervisor's process object across unexpected exits.
            // Only the dock watchdog needs this handle. Never reopen a recycled PID.
            self.process =
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, self.pid) }
                    .ok()
                    .map(|handle| unsafe { OwnedHandle::from_raw_handle(handle.0) });
        }
        self.last_check = Some(std::time::Instant::now());
        if !attached
            && !ending_session()
            && let Some(process) = self.process.take()
        {
            use windows::Win32::System::Threading::GetExitCodeProcess;
            let mut code = 0;
            // Borrow the query handle without delaying Explorer recovery.
            if unsafe { GetExitCodeProcess(HANDLE(process.as_raw_handle()), &raw mut code) }
                .is_ok()
            {
                crate::diagnostics::record_diagnostic(
                    "shell.supervisor",
                    &format!("Desktop lost, pid={} process status={code:#010x}", self.pid),
                );
            }
        }
        !attached
    }

    pub fn is_attached(&self) -> bool {
        self.window().is_some()
    }

    pub fn confirmed_sign_in_ready(&self) -> bool {
        self.sign_in
            && !ending_session()
            && !another_desktop(std::process::id())
            && self.window().is_some_and(|window| unsafe {
                GetPropW(window, RESPONSIVE_DOCK).0.addr() == std::process::id() as usize
            })
    }

    fn owned_shell(&self) -> Option<HWND> {
        if !self.sign_in {
            return None;
        }
        // SAFETY: These calls only inspect a borrowed window. Never accept another
        // shell's registration after recovery or a desktop change.
        unsafe {
            let target = windows::Win32::UI::WindowsAndMessaging::GetShellWindow();
            let mut pid = 0;
            (!target.is_invalid()
                && GetWindowThreadProcessId(target, Some(&raw mut pid)) != 0
                && (pid == self.pid
                    || self
                        .window()
                        .is_some_and(|host| view_process::owns(host, pid))))
            .then_some(target)
        }
    }

    /// A browser or local controller has a different shell HWND from the
    /// recovery wallpaper. This routes requests without claiming a panel opened.
    pub fn has_native_flyouts(&self) -> bool {
        self.owned_shell()
            .is_some_and(|shell| self.window().is_some_and(|wallpaper| shell != wallpaper))
    }

    pub(super) fn forward_view_event(&self, code: usize, window: isize) {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            PostMessageW, RegisterWindowMessageW,
        };
        use windows::core::w;
        static MESSAGE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        let Some(shell) = self.owned_shell() else {
            return;
        };
        // SAFETY: The desktop and controller can have different windows. A window
        // property alone is not proof of ownership. Check the receiver on each send.
        // Destruction notifications can refer to a window that no longer exists.
        unsafe {
            let target = HWND(GetPropW(shell, nickel_uwu::VIEW_EVENT_RECEIVER).0);
            let mut owner = 0;
            let mut shell_owner = 0;
            if GetWindowThreadProcessId(shell, Some(&raw mut shell_owner)) == 0
                || target.is_invalid()
                || GetWindowThreadProcessId(target, Some(&raw mut owner)) == 0
                || owner != shell_owner
            {
                return;
            }
            let msg =
                *MESSAGE.get_or_init(|| RegisterWindowMessageW(w!("Lotus.Lab.ViewEvent")));
            if msg != 0 {
                let _ = PostMessageW(Some(target), msg, WPARAM(code), LPARAM(window));
            }
        }
    }

    pub fn active_sign_in(&self) -> bool {
        self.sign_in && self.window().is_some() && !competing_desktop()
    }

    pub fn needs_recovery(&self) -> bool {
        self.sign_in && !ending_session() && self.window().is_none()
    }

    pub fn request_restart(&self) -> std::io::Result<()> {
        let window = self
            .window()
            .ok_or_else(|| std::io::Error::other("Desktop host exited"))?;
        unsafe {
            PostMessageW(Some(window), WM_CANCELMODE, WPARAM(0), LPARAM(0))?;
            PostMessageW(
                Some(window),
                RESTART,
                WPARAM(std::process::id() as usize),
                LPARAM(0),
            )?;
        }
        Ok(())
    }
}

pub fn running() -> bool {
    host().is_some()
}

/// A rehearsal on a separate desktop must not arm the user's next sign-in.
pub fn can_arm_trial() -> bool {
    use windows::Win32::System::StationsAndDesktops::{
        GetThreadDesktop, GetUserObjectInformationW, UOI_NAME,
    };
    use windows::Win32::System::Threading::GetCurrentThreadId;

    if ending_session() {
        return false;
    }
    if !running() {
        return desktop_present();
    }
    // The thread owns this borrowed desktop handle. Windows writes at most
    // the supplied byte count into the UTF-16 buffer.
    let Ok(desktop) = (unsafe { GetThreadDesktop(GetCurrentThreadId()) }) else {
        return false;
    };
    let mut name = [0_u16; 32];
    let read = unsafe {
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            u32::try_from(size_of_val(&name)).unwrap_or_default(),
            None,
        )
    };
    let end = name.iter().position(|&ch| ch == 0).unwrap_or(name.len());
    if read.is_err()
        || !String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("Default")
    {
        return false;
    }
    let Ok(tray) =
        (unsafe { FindWindowW(w!("Shell_TrayWnd"), w!("Lotus Notification Area")) })
    else {
        return false;
    };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(tray, Some(&raw mut pid)) };
    // This command runs outside the supervisor's inherited environment.
    let shell = unsafe { windows::Win32::UI::WindowsAndMessaging::GetShellWindow() };
    let same_owner = shell.is_invalid()
        || host().is_some_and(|background| {
            let mut owner = 0;
            let mut desktop = 0;
            // SAFETY: Each borrowed window is queried for its owning process only.
            unsafe {
                GetWindowThreadProcessId(background, Some(&raw mut owner));
                GetWindowThreadProcessId(shell, Some(&raw mut desktop));
            }
            owner != 0 && (owner == desktop || view_process::owns(background, desktop))
        });
    pid != 0 && same_owner && !another_tray(pid) && responsive(pid)
}

const MATERIAL: u32 = WM_APP + 58;
const MATERIAL_READY: u32 = WM_APP + 59;

pub fn request_material(enable: bool) -> Result<(), NativeError> {
    let window = unsafe { FindWindowW(CLASS, PCWSTR::null())? };
    unsafe {
        PostMessageW(
            Some(window),
            MATERIAL,
            WPARAM(usize::from(enable)),
            LPARAM(0),
        )?;
    }
    Ok(())
}

pub fn request_return() -> Result<(), NativeError> {
    let window = unsafe { FindWindowW(CLASS, PCWSTR::null())? };
    unsafe {
        PostMessageW(Some(window), WM_CANCELMODE, WPARAM(0), LPARAM(0))?;
        PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0))?;
    }
    Ok(())
}

/// Only the Windows policy itself can select sign-in mode. Never modify it here.
pub fn selected_by_policy(executable: &Path) -> bool {
    selected_launcher(executable).is_some()
}

// Winlogon registers the fixed launcher, even when a versioned child owns the
// session. Only the selected payload may inherit that launcher's identity.
fn launcher_for(
    executable: &Path,
    root: Option<std::path::PathBuf>,
    selected_payload: impl FnOnce(&Path) -> Option<std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    let launcher = root.map_or_else(
        || executable.to_owned(),
        |root| root.join("lotus-shell.exe"),
    );
    if launcher != executable && selected_payload(&launcher).as_deref() != Some(executable)
    {
        return None;
    }
    Some(launcher)
}

fn selected_launcher(executable: &Path) -> Option<std::path::PathBuf> {
    let launcher = launcher_for(
        executable,
        crate::update::installed_root(executable),
        |path| crate::update::boot_payload(path).ok().flatten(),
    )?;
    let key = windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Policies\System")
        .ok()?;
    let value = key.get_string("Shell").ok()?;
    let command = value.trim();
    let path = command
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(command);
    (Path::new(path).canonicalize().ok()? == launcher.canonicalize().ok()?)
        .then_some(launcher)
}

/// Userinit normally releases Welcome itself. Only take responsibility when
/// Windows has explicitly delegated the switch to this sign-in executable.
pub fn finish_desktop_switch() {
    use windows::Win32::System::Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent};

    use crate::diagnostics::{record_diagnostic, record_message};

    const LOG: &str = "shell.desktop_switch";
    let Some(launcher) = std::env::current_exe()
        .ok()
        .and_then(|exe| selected_launcher(&exe))
    else {
        record_diagnostic(LOG, "No matching sign-in launcher");
        return;
    };
    let key = format!(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\ShellPrograms\{}",
        launcher.display()
    );
    if windows_registry::LOCAL_MACHINE
        .open(&key)
        .and_then(|entry| entry.get_u32("HandlesShellDesktopSwitchEvent"))
        .ok()
        != Some(1)
    {
        record_diagnostic(LOG, "Windows controls desktop reveal");
        return;
    }
    if ending_session() || !desktop_present() || competing_desktop() {
        record_diagnostic(LOG, "Desktop ownership or session check failed");
        return;
    }

    // SAFETY: Open only the existing event in this session. Never create or
    // reset it. Transfer the non-inheritable handle to an owner immediately.
    let result = unsafe {
        OpenEventW(EVENT_MODIFY_STATE, false, w!("ShellDesktopSwitchEvent")).and_then(
            |event| {
                let _owner = OwnedHandle::from_raw_handle(event.0);
                SetEvent(event)
            },
        )
    };
    match result {
        Ok(()) => record_diagnostic(LOG, "Desktop switch signalled after first frame"),
        Err(error) => record_message(LOG, &error.to_string()),
    }
}

pub(crate) fn windows_directory() -> std::io::Result<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;

    use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
    let mut buffer = [0_u16; 260];
    let count = unsafe { GetWindowsDirectoryW(Some(&mut buffer)) } as usize;
    if count == 0 || count >= buffer.len() {
        return Err(std::io::Error::last_os_error());
    }
    Ok(std::ffi::OsString::from_wide(&buffer[..count]).into())
}

pub fn ending_session() -> bool {
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

/// Advertise readiness only after the first frame. The property belongs to
/// this window and disappears with it, including after an abrupt process exit.
pub fn ready(window: WindowHandle) -> Result<(), NativeError> {
    let marker = HANDLE(std::ptr::without_provenance_mut(1));
    unsafe { SetPropW(window.raw(), READY, Some(marker))? };

    // Wake the supervisor now instead of waiting for the next one-second
    // health check. This is only a hint. The parent verifies the marker and
    // pumps a responsiveness check even when a message arrives first.
    if let Some(parent) = Supervisor::inherited().and_then(|host| host.window()) {
        let pid = WPARAM(std::process::id() as usize);
        // SAFETY: Only scalar data is posted to the verified supervisor.
        let _ = unsafe { PostMessageW(Some(parent), FIRST_FRAME, pid, LPARAM(0)) };
    }
    Ok(())
}

fn dock(pid: u32) -> Option<HWND> {
    let hwnd = unsafe { FindWindowW(w!("Lotus.NativeWindow"), w!("Lotus")) }.ok()?;
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut owner)) };
    (pid == owner).then_some(hwnd)
}

pub fn responsive(pid: u32) -> bool {
    let Some(window) = dock(pid) else {
        return false;
    };
    unsafe {
        !GetPropW(window, READY).is_invalid()
            && SendMessageTimeoutW(
                window,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                150,
                None,
            )
            .0 != 0
    }
}

/// Called by the supervisor only after a successful response from its child.
pub fn confirm_dock_ready(pid: u32) -> Result<(), NativeError> {
    let window = unsafe { FindWindowW(CLASS, PCWSTR::null())? };
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut owner)) };
    if owner != std::process::id() {
        return Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_ACCESSDENIED,
        )
        .into());
    }
    let marker = HANDLE(std::ptr::without_provenance_mut(pid as usize));
    unsafe { SetPropW(window, RESPONSIVE_DOCK, Some(marker))? };
    desktop_view::dock_changed(window);
    Ok(())
}

pub fn close_dock(pid: u32) {
    if let Some(window) = dock(pid) {
        let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

#[test]
fn welcome_follows_the_fixed_launcher_only_for_the_selected_release() {
    let root = Path::new(r"C:\Lotus");
    let fixed = root.join("lotus-shell.exe");
    let active = root.join(r"releases\2.0.0\lotus-shell.exe");
    let stale = root.join(r"releases\1.0.0\lotus-shell.exe");
    let resolve = |exe: &Path| {
        launcher_for(exe, Some(root.to_owned()), |launcher| {
            assert_eq!(launcher, fixed.as_path());
            Some(active.clone())
        })
    };

    assert_eq!(resolve(&fixed).as_ref(), Some(&fixed));
    assert_eq!(resolve(&active).as_ref(), Some(&fixed));
    assert_eq!(resolve(&stale), None);
    assert_eq!(launcher_for(&active, Some(root.to_owned()), |_| None), None);
}
