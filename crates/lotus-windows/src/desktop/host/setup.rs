//! The interactive setup command owns only the policy for this installation.
//! All grant and profile writes stay in the original, unelevated process.
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, INFINITE, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_OK, MB_YESNO, MessageBoxW, SW_SHOWNORMAL,
};
use windows::core::{HSTRING, w};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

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

fn check(exe: &Path, enable: bool) -> Result<()> {
    let expected = crate::search_catalog::known_folder(&FOLDERID_LocalAppData)
        .ok_or("Cannot find the current user profile.")?
        .join(r"Programs\Lotus\lotus-shell.exe");
    if exe != expected {
        return Err(
            "Use the installed launcher and approve with the same Windows account.".into(),
        );
    }
    let current = shell(CURRENT_USER, POLICY)?;
    if !enable {
        if current.as_deref() != Some(&format!("\"{}\"", exe.display())) {
            return Err("The desktop choice changed. No policy was removed.".into());
        }
        return Ok(());
    }
    if current.is_some()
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
    super::verify_daily_services()?;
    super::verified::verify(&[], "shell32.dll", super::desktop_view::SHELL32).map_err(
        |_| {
            "This Windows build has not been verified. Keep Windows Explorer selected."
                .into()
        },
    )
}

pub fn apply(exe: &Path, enable: bool) -> Result<()> {
    check(exe, enable)?;
    let question = if enable {
        "Use Lotus instead of Windows Explorer for your desktop and taskbar at every sign-in?\n\nWindows Home may ignore this setting. To switch back, open Lotus desktop choice from Start or run lotus-shell.exe --choose-desktop from the installation folder."
    } else {
        "Restore Windows Explorer for future sign-ins? Your current session and settings will stay as they are."
    };
    // SAFETY: Both modal dialog strings remain valid until the dialog returns.
    if unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(question),
            w!("lotus"),
            MB_YESNO | MB_DEFBUTTON2,
        )
    } != IDYES
    {
        return Err("Desktop selection cancelled.".into());
    }
    check(exe, enable)?;
    let key = CURRENT_USER.create(POLICY)?;
    if enable {
        key.set_string("Shell", format!("\"{}\"", exe.display()))?;
    } else {
        key.remove_value("Shell")?;
    }
    Ok(())
}

fn request(exe: &Path, enable: bool) -> Result<bool> {
    let file = HSTRING::from(exe.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>())?,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        lpParameters: if enable {
            w!("--select-lotus")
        } else {
            w!("--restore-windows")
        },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: Parameters are fixed literals, the image is this installed executable,
    // and the process handle is transferred once and kept alive through the wait.
    unsafe {
        ShellExecuteExW(&raw mut info)?;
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
        Ok(status == 0)
    }
}

pub fn choose(
    exe: &Path,
    arm: fn(&Path, bool) -> Result<()>,
    cancel: fn() -> Result<()>,
) -> Result<()> {
    let result = (|| -> Result<()> {
        let enable = !super::selected_by_policy(exe);
        check(exe, enable)?;
        if !request(exe, enable)? {
            return Err("Desktop choice was cancelled or could not be applied. Check that you approved with the same account.".into());
        }
        if enable {
            if let Err(error) = arm(exe, true) {
                if super::selected_by_policy(exe) && !request(exe, false)? {
                    return Err("Sign-in failed. Open Lotus desktop choice again to restore Windows before signing out.".into());
                }
                return Err(error);
            }
        } else {
            if shell(CURRENT_USER, POLICY)?.is_some() {
                return Err("Windows still has a custom desktop selected.".into());
            }
            cancel()?;
        }
        let text = if enable {
            w!(
                "Lotus is selected. Save your work, sign out and sign back in to set up your dock. If Windows Home opens Explorer instead, restore Windows using Lotus desktop choice."
            )
        } else {
            w!(
                "Windows Explorer is selected for your next sign-in. Sign out and back in before uninstalling Lotus."
            )
        };
        // SAFETY: Modal dialog uses only static strings.
        unsafe {
            MessageBoxW(None, text, w!("lotus"), MB_OK);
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
                MB_OK | MB_ICONERROR,
            );
        }
    }
    result
}
