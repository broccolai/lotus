//! Shell window registration for the host process.

#[cfg(target_os = "windows")]
pub(crate) struct ShellWindowGuard {
    pub(crate) window: windows::Win32::Foundation::HWND,
}

#[cfg(target_os = "windows")]
impl ShellWindowGuard {
    pub(crate) fn local_desktop() -> Option<windows::Win32::Foundation::HWND> {
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowW, GetShellWindow, GetWindowThreadProcessId,
        };
        use windows::core::{PCWSTR, w};
        // SAFETY: Only the local Shell32 browser can substitute for our own
        // registration. Never adopt another process's desktop.
        unsafe {
            let shell = GetShellWindow();
            let mut pid = 0;
            (GetWindowThreadProcessId(shell, Some(&mut pid)) != 0
                && pid == std::process::id()
                && FindWindowW(w!("Progman"), PCWSTR::null()).ok() == Some(shell))
            .then_some(shell)
        }
    }

    pub(crate) fn register(
        desktop: Option<windows::Win32::Foundation::HWND>,
    ) -> Option<Self> {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, GetShellWindow, WINDOW_EX_STYLE, WS_POPUP,
        };
        use windows::core::w;

        let existing = unsafe { GetShellWindow() };
        if !existing.is_invalid() && desktop != Some(existing) {
            eprintln!("phase=shell-window result=already-registered");
            return None;
        }
        // SAFETY: STATIC is a system-defined class. The hidden top-level
        // window is owned by this thread for the lifetime of the guard.
        let window = match unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Nickel UWU host"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        } {
            Ok(window) => window,
            Err(error) => {
                eprintln!(
                    "phase=create-shell-window hresult={:?} error={error}",
                    error.code()
                );
                return None;
            }
        };
        let guard = Self { window };
        if let Some(desktop) = desktop {
            // Only the message window belongs to us. Revalidate the browser
            // after CreateWindowExW, which can dispatch messages reentrantly.
            return (Self::local_desktop() == Some(desktop)).then_some(guard);
        }

        // The local controller has no browser. Only this path registers its
        // private HWND. User32 is already imported for the window's lifetime.
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        use windows::core::{BOOL, s};
        type Register = unsafe extern "system" fn(HWND, HWND) -> BOOL;
        // SAFETY: The optional export takes the shell HWND and an optional
        // list view. Never replace a desktop claimed during window creation.
        unsafe {
            let user = GetModuleHandleW(w!("user32.dll")).ok()?;
            let procedure = GetProcAddress(user, s!("SetShellWindowEx"))?;
            let register: Register = std::mem::transmute(procedure);
            if !GetShellWindow().is_invalid()
                || !register(window, HWND::default()).as_bool()
                || GetShellWindow() != window
            {
                return None;
            }
        }
        Some(guard)
    }
}

#[cfg(target_os = "windows")]
impl Drop for ShellWindowGuard {
    fn drop(&mut self) {
        use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

        // SAFETY: The current thread created this window and owns its lifetime.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}
