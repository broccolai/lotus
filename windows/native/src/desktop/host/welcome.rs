//! The registration follows the fixed launcher across versioned updates.
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent};
use windows::core::{HRESULT, w};
use windows_registry::{LOCAL_MACHINE, Value};

use crate::diagnostics::{record_diagnostic, record_message};

const LOG: &str = "shell.desktop_switch";
const VALUE: &str = "HandlesShellDesktopSwitchEvent";
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// Userinit formats the Shell command directly into ShellPrograms. The quotes
// delimit the executable for CreateProcess but are literal in the registry.
pub(super) fn command(launcher: &Path) -> Result<String> {
    let path = launcher.to_str().ok_or("Unsupported launcher path.")?;
    Ok(format!(r#""{path}""#))
}

fn key(command: &str) -> String {
    format!(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\ShellPrograms\{command}"
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Registration {
    Missing,
    Enabled,
    Conflict,
}

fn classify(value: Option<Value>) -> Registration {
    match value {
        None => Registration::Missing,
        Some(v) if v == Value::from(1_u32) => Registration::Enabled,
        Some(_) => Registration::Conflict,
    }
}

pub(super) fn registration(command: &str) -> Result<Registration> {
    match LOCAL_MACHINE
        .open(key(command))
        .and_then(|k| k.get_value(VALUE))
    {
        Ok(value) => Ok(classify(Some(value))),
        Err(e) if [HRESULT::from_win32(2), HRESULT::from_win32(3)].contains(&e.code()) => {
            Ok(classify(None))
        }
        Err(e) => Err(e.into()),
    }
}

// Never replace a foreign value or delete a key with unrelated settings.
pub(super) fn change(command: &str, enable: bool) -> Result<bool> {
    let expected = match (registration(command)?, enable) {
        (Registration::Missing, true) => {
            LOCAL_MACHINE.create(key(command))?.set_u32(VALUE, 1)?;
            Registration::Enabled
        }
        (Registration::Enabled, false) => {
            LOCAL_MACHINE.create(key(command))?.remove_value(VALUE)?;
            Registration::Missing
        }
        (Registration::Conflict, true) => {
            return Err("Conflicting Welcome registration.".into());
        }
        _ => return Ok(false),
    };
    if registration(command)? != expected {
        return Err("Could not confirm the Welcome registration.".into());
    }
    Ok(true)
}

fn event(exe: &Path) -> Option<OwnedHandle> {
    let command = super::selected_shell_command(exe)?;
    if registration(&command).ok()? != Registration::Enabled {
        return None;
    }
    // SAFETY: Only open the existing session event. Never create or reset it.
    unsafe {
        OpenEventW(EVENT_MODIFY_STATE, false, w!("ShellDesktopSwitchEvent"))
            .ok()
            .map(|h| OwnedHandle::from_raw_handle(h.0))
    }
}

fn reveal(event: &OwnedHandle, reason: &str) -> bool {
    // SAFETY: The borrowed handle stays valid throughout the call.
    match unsafe { SetEvent(HANDLE(event.as_raw_handle())) } {
        Ok(()) => {
            record_diagnostic(LOG, reason);
            true
        }
        Err(error) => {
            record_message(LOG, &error.to_string());
            false
        }
    }
}

static GUARD: Mutex<Option<ChildStdin>> = Mutex::new(None);

pub fn begin_desktop_switch(exe: &Path) {
    let Some(handle) = event(exe) else {
        record_diagnostic(
            LOG,
            "Windows controls desktop reveal or the event is unavailable",
        );
        return;
    };
    match Command::new(exe)
        .arg("--welcome-guard")
        .stdin(Stdio::piped())
        .spawn()
    {
        Ok(mut child) => {
            *GUARD
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = child.stdin.take();
        }
        Err(error) => {
            record_message(LOG, &error.to_string());
            reveal(
                &handle,
                "Released Welcome because the guard could not start",
            );
        }
    }
}

/// True only when this call successfully signalled the existing Welcome event.
pub fn finish_desktop_switch() -> bool {
    if super::ending_session() || !super::desktop_present() || super::competing_desktop() {
        record_diagnostic(LOG, "Desktop ownership or session check failed");
        return false;
    }
    if let Some(handle) = std::env::current_exe().ok().and_then(|exe| event(&exe))
        && reveal(&handle, "Desktop switch signalled after first frame")
    {
        notify_guard(1);
        return true;
    }
    false
}

// EOF during recovery still lets the guard take over if the supervisor dies.
pub fn finish_recovery() {
    notify_guard(2);
}

fn notify_guard(signal: u8) {
    if let Some(mut pipe) = GUARD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
    {
        let _ = pipe.write_all(&[signal]);
    }
}

// The supervisor owns the only writer. EOF covers a crash, and the deadline
// bounds a stalled first frame. Never start a competing shell on a slow boot.
pub fn guard_desktop_switch(exe: &Path) -> Result<()> {
    let handle = event(exe).ok_or("Welcome delegation unavailable")?;
    let result = wait_for_frame(Duration::from_secs(15));
    if result != Handoff::Ready && !super::ending_session() {
        reveal(&handle, "Released Welcome before first frame for recovery");
        if result == Handoff::Exited {
            std::thread::sleep(Duration::from_secs(2));
            if !super::ending_session() && !super::running() {
                crate::desktop::return_to_windows()?;
            }
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum Handoff {
    Ready,
    RecoveryAttempted,
    Exited,
    Timeout,
}

fn wait_for_frame(deadline: Duration) -> Handoff {
    let (tx, rx) = mpsc::channel();
    if std::thread::Builder::new()
        .spawn(move || {
            let mut byte = [0];
            let state = match std::io::stdin().read(&mut byte) {
                Ok(1) if byte == [1] => Handoff::Ready,
                Ok(1) if byte == [2] => Handoff::RecoveryAttempted,
                Ok(0) => Handoff::Exited,
                Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Handoff::Exited,
                _ => Handoff::Timeout,
            };
            let _ = tx.send(state);
        })
        .is_err()
    {
        return Handoff::Timeout;
    }
    rx.recv_timeout(deadline).unwrap_or(Handoff::Timeout)
}

#[test]
fn welcome_requires_exact_dword_and_preserves_foreign_values() {
    assert_eq!(classify(None), Registration::Missing);
    assert_eq!(classify(Some(1_u32.into())), Registration::Enabled);
    for v in [0_u32.into(), 2_u32.into(), 1_u64.into(), Value::from("1")] {
        assert_eq!(classify(Some(v)), Registration::Conflict);
    }
}
