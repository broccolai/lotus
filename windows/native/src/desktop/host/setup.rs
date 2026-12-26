//! Interactive setup owns the desktop choice and its matching Welcome handoff.
//! All grant and profile writes stay in the original, unelevated process.
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Registry::{KEY_QUERY_VALUE, KEY_SET_VALUE};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, INFINITE, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_YESNO, MessageBoxW,
    SW_SHOWNORMAL,
};
use windows::core::{HSTRING, w};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Transaction, Value};

use super::welcome::{self, Registration};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const POLICY: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\System";
const WINLOGON: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";

fn shell(root: &Key, path: &str) -> Result<Option<String>> {
    match root.open(path).and_then(|k| k.get_string("Shell")) {
        Ok(command) => Ok(Some(command)),
        Err(e) if e.code() == windows::core::HRESULT::from_win32(2) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn launcher(exe: &Path) -> Result<PathBuf> {
    let root = crate::system::folders::known_folder(&FOLDERID_LocalAppData)
        .ok_or("Cannot find this user profile.")?
        .join(r"Programs\Lotus");
    let fixed = root.join("lotus-shell.exe");
    let versioned = root
        .join("releases")
        .join(env!("CARGO_PKG_VERSION"))
        .join("lotus-shell.exe");
    if exe != fixed && exe != versioned && exe != root.join("lotus-recovery.exe") {
        return Err("Use the installed Lotus desktop choice with the same account.".into());
    }
    Ok(fixed)
}

fn repair_target(exe: &Path) -> Result<String> {
    let fixed = launcher(exe)?;
    let active = crate::update::boot_payload(&fixed)?.unwrap_or_else(|| fixed.clone());
    if active != exe
        || !super::selected_by_policy(&fixed)
        || !super::running()
        || crate::update::installed_root(exe).is_none()
    {
        return Err("Open Settings in the current Lotus desktop.".into());
    }
    let command = welcome::command(&fixed)?;
    if CURRENT_USER.open(POLICY)?.get_value("Shell")? != Value::from(command.as_str()) {
        return Err("Unexpected sign-in command. No changes made.".into());
    }
    Ok(command)
}

pub fn needs_welcome_repair() -> bool {
    if !super::Supervisor::inherited().is_some_and(|s| s.active_sign_in()) {
        return false;
    }
    std::env::current_exe()
        .ok()
        .and_then(|dock| repair_target(&dock.with_file_name("lotus-shell.exe")).ok())
        .and_then(|command| welcome::registration(&command).ok())
        == Some(Registration::Missing)
}

pub fn request_repair() -> Result<bool> {
    let exe = std::env::current_exe()?.with_file_name("lotus-shell.exe");
    let command = repair_target(&exe)?;
    verify_desktop()?;
    if !request(&exe, w!("--repair-welcome"))? {
        return Ok(false);
    }
    if welcome::registration(&command)? != Registration::Enabled {
        return Err("Windows did not retain the sign-in handoff.".into());
    }
    Ok(true)
}

pub fn apply_repair(exe: &Path) -> Result<()> {
    let command = repair_target(exe)?;
    welcome::change(&command, true)?;
    Ok(())
}

// Match exactly what set_string wrote, including REG_SZ and the terminator.
// A damaged installation may no longer have a file to canonicalize.
fn check_restore(key: &Key, exe: &Path) -> Result<()> {
    if key.get_value("Shell")? != Value::from(welcome::command(exe)?.as_str()) {
        return Err("The desktop choice changed. No policy was removed.".into());
    }
    Ok(())
}

fn check(exe: &Path, enable: bool) -> Result<()> {
    let expected = crate::system::folders::known_folder(&FOLDERID_LocalAppData)
        .ok_or("Cannot find the current user profile.")?
        .join(r"Programs\Lotus\lotus-shell.exe");
    if exe != expected {
        return Err(
            "Use the installed launcher and approve with the same Windows account.".into(),
        );
    }
    if !enable {
        return check_restore(&CURRENT_USER.open(POLICY)?, exe);
    }
    if shell(CURRENT_USER, POLICY)?.is_some()
        || shell(LOCAL_MACHINE, POLICY)?.is_some()
        || shell(CURRENT_USER, WINLOGON)?.is_some()
        || !shell(LOCAL_MACHINE, WINLOGON)?
            .is_some_and(|s| s.eq_ignore_ascii_case("explorer.exe"))
    {
        return Err(
            "A custom or managed desktop is already configured. No changes made.".into(),
        );
    }
    if !super::can_arm_trial()
        || super::running()
        || !["lotus.exe", "lotus-settings.exe"]
            .iter()
            .all(|file| exe.with_file_name(file).is_file())
    {
        return Err(
            "Open setup from Windows Explorer with all Lotus files installed.".into(),
        );
    }
    verify_desktop()
}

pub fn verify_desktop() -> Result<()> {
    super::native_trial::verify_services(super::compatibility::Capability::DesktopSetup)
}

pub fn apply(exe: &Path, enable: bool) -> Result<()> {
    let fixed = launcher(exe)?;
    let exe = fixed.as_path();
    check(exe, enable)?;
    let command = welcome::command(exe)?;
    let question = if enable {
        "Replace Windows Explorer with Lotus at sign-in?\n\nTo undo, open Lotus desktop choice. Windows Home may ignore this setting."
    } else {
        "Remove Lotus as your sign-in desktop?\n\nThis leaves your current session open and keeps your Lotus settings. Windows normally starts Explorer the next time you sign in."
    };
    // SAFETY: Both modal dialog strings remain valid until the dialog returns.
    if unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(question),
            w!("lotus"),
            MB_YESNO | MB_DEFBUTTON2 | MB_SETFOREGROUND,
        )
    } != IDYES
    {
        return Err("Desktop selection cancelled.".into());
    }
    if enable {
        check(exe, true)?;
        let key = CURRENT_USER.create(POLICY)?;
        let added = welcome::change(&command, true)?;
        if let Err(error) = key.set_string("Shell", &command) {
            if added {
                welcome::change(&command, false)?;
            }
            return Err(error.into());
        }
    } else {
        // Compare and remove together after consent. Never create a missing
        // policy key or retry a conflicting removal outside the transaction.
        let transaction = Transaction::new()?;
        let key = CURRENT_USER
            .options()
            .access((KEY_QUERY_VALUE | KEY_SET_VALUE).0)
            .transaction(&transaction)
            .open(POLICY)?;
        check_restore(&key, exe)?;
        key.remove_value("Shell")?;
        drop(key);
        transaction.commit()?;
        // Never trap the user in Lotus if machine configuration is locked.
        if let Err(error) = welcome::change(&command, false) {
            crate::diagnostics::record_message("setup.welcome_cleanup", &error.to_string());
        }
    }
    Ok(())
}

fn request(exe: &Path, command: windows::core::PCWSTR) -> Result<bool> {
    let file = HSTRING::from(exe.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>())?,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        lpParameters: command,
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: Parameters are fixed literals, the image is this installed executable,
    // and the process handle is transferred once and kept alive through the wait.
    unsafe {
        if let Err(error) = ShellExecuteExW(&raw mut info) {
            if error.code() == windows::core::HRESULT::from_win32(1223) {
                return Ok(false);
            }
            return Err(error.into());
        }
        if info.hProcess.is_invalid() {
            return Err("Windows did not return a setup process.".into());
        }
        let child = OwnedHandle::from_raw_handle(info.hProcess.0);
        let process = HANDLE(child.as_raw_handle());
        if WaitForSingleObject(process, INFINITE) != WAIT_OBJECT_0 {
            return Err("Could not verify the desktop choice.".into());
        }
        let mut status = 1;
        GetExitCodeProcess(process, &raw mut status)?;
        if status != 0 {
            return Err(
                "Desktop setup did not complete. Approve with the same account.".into(),
            );
        }
        Ok(true)
    }
}

pub fn choose(
    exe: &Path,
    arm: fn(&Path, bool) -> Result<()>,
    cancel: fn() -> Result<()>,
) -> Result<()> {
    desktop_choice(exe, Some(arm), cancel)
}

/// Recovery shortcuts must never offer to enable Lotus, even on a second click.
pub fn restore_desktop(exe: &Path, cancel: fn() -> Result<()>) -> Result<()> {
    desktop_choice(exe, None, cancel)
}

type Arm = fn(&Path, bool) -> Result<()>;

fn desktop_choice(
    helper: &Path,
    arm: Option<Arm>,
    cancel: fn() -> Result<()>,
) -> Result<()> {
    let result = (|| -> Result<()> {
        let fixed = launcher(helper)?;
        let exe = fixed.as_path();
        let arm = match shell(CURRENT_USER, POLICY)? {
            Some(_) => None,
            None => Some(arm.ok_or("No Lotus sign-in policy to remove. Nothing changed.")?),
        };
        let enable = arm.is_some();
        check(exe, enable)?;
        if !request(
            helper,
            if enable {
                w!("--select-lotus")
            } else {
                w!("--restore-windows")
            },
        )? {
            return Err("Desktop unchanged. Approve with the same Windows account.".into());
        }
        if let Some(arm) = arm {
            if let Err(error) = arm(exe, true) {
                if super::selected_by_policy(exe)
                    && !matches!(request(helper, w!("--restore-windows")), Ok(true))
                {
                    return Err("Sign-in failed. Open Lotus desktop choice again to restore Windows before signing out.".into());
                }
                return Err(error);
            }
        } else {
            if shell(CURRENT_USER, POLICY)?.is_some() {
                return Err("Windows still has a custom desktop selected.".into());
            }
            cancel().map_err(|error| {
                format!("Lotus sign-in policy was removed, but permission cleanup failed.\n\n{error}")
            })?;
        }
        let text = if enable {
            w!("Sign out and back in to start Lotus.")
        } else {
            w!(
                "Lotus sign-in policy removed. Save your work, then sign out and back in. Check that the Windows desktop appears before uninstalling Lotus."
            )
        };
        // SAFETY: Modal dialog uses only static strings.
        unsafe {
            MessageBoxW(None, text, w!("lotus"), MB_OK | MB_SETFOREGROUND);
        }
        Ok(())
    })();
    if let Err(error) = &result {
        // SAFETY: The owned text lives until MessageBoxW returns.
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(error.to_string()),
                w!("lotus"),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
            );
        }
    }
    result
}
