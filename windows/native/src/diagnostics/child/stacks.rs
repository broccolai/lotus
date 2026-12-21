//! The creating thread owns the debug port. Never attach by PID or follow descendants.
use std::fs::{self, OpenOptions};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};
use std::sync::{Mutex, mpsc};
use std::{io, thread};

use windows::Win32::Foundation::{
    CloseHandle, DBG_CONTINUE, DBG_EXCEPTION_NOT_HANDLED, EXCEPTION_BREAKPOINT, HANDLE,
};
use windows::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_ALL_AMD64, CREATE_PROCESS_DEBUG_EVENT, ContinueDebugEvent,
    DEBUG_EVENT, DebugActiveProcessStop, DebugSetProcessKillOnExit, EXCEPTION_DEBUG_EVENT,
    EXCEPTION_POINTERS, EXCEPTION_RECORD, EXIT_PROCESS_DEBUG_EVENT, GetThreadContext,
    LOAD_DLL_DEBUG_EVENT, MINIDUMP_CALLBACK_INFORMATION, MINIDUMP_EXCEPTION_INFORMATION,
    MINIDUMP_TYPE, MINIDUMP_USER_STREAM_INFORMATION, MiniDumpNormal, WaitForDebugEventEx,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Threading::{
    DEBUG_ONLY_THIS_PROCESS, INFINITE, OpenThread, THREAD_GET_CONTEXT,
    THREAD_QUERY_INFORMATION,
};
use windows::core::{BOOL, Owned, s, w};

use super::{Report, Role, Stage, directory};

pub(super) fn spawn(
    mut command: Command,
    report: &Report,
    stage: Stage,
) -> io::Result<Child> {
    let program = Path::new(command.get_program());
    let expected = match report.role {
        Role::Dock => "lotus.exe",
        _ => "lotus-shell.exe",
    };
    let Ok(root) = directory() else {
        return command.spawn();
    };
    let folder = root.join("stacks");
    if !program.is_absolute()
        || !program
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(expected))
        || !folder
            .join(format!("{:?}.enabled", report.role))
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() == 0)
    {
        return command.spawn();
    }
    let (send, receive) = mpsc::sync_channel::<Command>(0);
    let (reply, result) = mpsc::sync_channel(0);
    let mut observer = report.clone();
    let worker = thread::Builder::new()
        .name("crash observer".into())
        .spawn(move || {
            let Ok(mut launch) = receive.recv() else {
                return;
            };
            // All Report callers use fresh commands with default creation flags.
            let Ok(child) = launch.creation_flags(DEBUG_ONLY_THIS_PROCESS.0).spawn() else {
                observer.event(stage, "CaptureUnavailable");
                let _ = reply.send(launch.creation_flags(0).spawn());
                return;
            };
            observer.pid = child.id();
            // SAFETY: this thread just created the sole debuggee on its port.
            if unsafe { DebugSetProcessKillOnExit(false) }.is_err() {
                detach(&observer, stage);
                let _ = reply.send(Ok(child));
                return;
            }
            observer.event(stage, "CaptureStarted");
            let _ = reply.send(Ok(child));
            if observe(&observer, &folder).is_err() {
                detach(&observer, stage);
            }
        });
    if worker.is_err() {
        report.event(stage, "CaptureUnavailable");
        return command.spawn();
    }

    if let Err(mut error) = send.send(command) {
        return error.0.spawn();
    }
    result.recv().map_err(io::Error::other)?
}

fn detach(report: &Report, stage: Stage) {
    // SAFETY: only the creating debugger thread can detach this child.
    let _ = unsafe { DebugActiveProcessStop(report.pid) };
    report.event(stage, "CaptureUnavailable");
}

fn observe(report: &Report, folder: &Path) -> windows::core::Result<()> {
    let mut initial = true;
    let mut process = HANDLE::default();
    loop {
        let mut event = DEBUG_EVENT::default();
        // SAFETY: a successful wait initializes the union member selected by the event code.
        unsafe { WaitForDebugEventEx(&raw mut event, INFINITE)? };
        let mut disposition = DBG_CONTINUE;
        match event.dwDebugEventCode {
            CREATE_PROCESS_DEBUG_EVENT => {
                // SAFETY: OS owns process/thread handles through their continued exit events.
                let info = unsafe { event.u.CreateProcessInfo };
                process = info.hProcess;
                close_image(info.hFile);
            }
            LOAD_DLL_DEBUG_EVENT => close_image(unsafe { event.u.LoadDll.hFile }),
            EXCEPTION_DEBUG_EVENT => {
                // SAFETY: the debuggee remains stopped until ContinueDebugEvent below.
                let info = unsafe { event.u.Exception };
                let record = info.ExceptionRecord;
                if initial
                    && info.dwFirstChance != 0
                    && record.ExceptionCode == EXCEPTION_BREAKPOINT
                {
                    initial = false;
                } else {
                    disposition = DBG_EXCEPTION_NOT_HANDLED;
                    if info.dwFirstChance == 0 {
                        let slot = dump(folder, process, &event, record).unwrap_or(0);
                        let code = record.ExceptionCode.0.cast_unsigned();
                        let tid = event.dwThreadId;
                        let mut detail =
                            format!("Unhandled code=0x{code:08X} tid={tid} slot={slot}");
                        if code == 0xC000_0409 && record.NumberParameters > 0 {
                            use std::fmt::Write;
                            let _ = write!(
                                detail,
                                " fast_fail={}",
                                record.ExceptionInformation[0]
                            );
                        }
                        report.event(Stage::Capture, &detail);
                    }
                }
            }
            _ => {}
        }
        // SAFETY: resume exactly the event returned on this thread, including EXIT_PROCESS.
        unsafe { ContinueDebugEvent(event.dwProcessId, event.dwThreadId, disposition)? };
        if event.dwDebugEventCode == EXIT_PROCESS_DEBUG_EVENT {
            return Ok(());
        }
    }
}

fn close_image(file: HANDLE) {
    if !file.is_invalid() {
        // SAFETY: CREATE_PROCESS and LOAD_DLL transfer their image file handles to us.
        let _ = unsafe { CloseHandle(file) };
    }
}

#[repr(align(16))]
struct Aligned(CONTEXT);

type WriteDump = unsafe extern "system" fn(
    HANDLE,
    u32,
    HANDLE,
    MINIDUMP_TYPE,
    *const MINIDUMP_EXCEPTION_INFORMATION,
    *const MINIDUMP_USER_STREAM_INFORMATION,
    *const MINIDUMP_CALLBACK_INFORMATION,
) -> BOOL;

static WRITER: Mutex<()> = Mutex::new(());

fn dump(
    folder: &Path,
    process: HANDLE,
    event: &DEBUG_EVENT,
    mut record: EXCEPTION_RECORD,
) -> Option<u8> {
    // SAFETY: the faulting thread is stopped and its ID cannot be reused during the event.
    let thread = unsafe {
        OpenThread(
            THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
            false,
            event.dwThreadId,
        )
    }
    .ok()?;
    // SAFETY: OpenThread transferred one owned handle.
    let _owner = unsafe { OwnedHandle::from_raw_handle(thread.0) };
    let mut context = Aligned(CONTEXT {
        ContextFlags: CONTEXT_ALL_AMD64,
        ..Default::default()
    });
    // SAFETY: aligned writable AMD64 context, stopped thread.
    unsafe { GetThreadContext(thread, &raw mut context.0) }.ok()?;
    record.ExceptionRecord = std::ptr::null_mut();
    let mut pointers = EXCEPTION_POINTERS {
        ExceptionRecord: &raw mut record,
        ContextRecord: &raw mut context.0,
    };
    let info = MINIDUMP_EXCEPTION_INFORMATION {
        ThreadId: event.dwThreadId,
        ExceptionPointers: &raw mut pointers,
        ClientPointers: false.into(),
    };
    // DbgHelp is single-threaded. CREATE_NEW also arbitrates between observers in different processes.
    let _guard = WRITER.lock().ok()?;
    // Keep DbgHelp out of normal startup, including on stripped Windows installs.
    // SAFETY: own the system DLL through the call and use its exported SDK signature.
    let library = unsafe {
        Owned::new(
            LoadLibraryExW(w!("dbghelp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?,
        )
    };
    let write_dump: WriteDump =
        unsafe { std::mem::transmute(GetProcAddress(*library, s!("MiniDumpWriteDump"))?) };
    for slot in 1..=3 {
        let path = folder.join(format!("child-{slot}.dmp"));
        let file = match OpenOptions::new().create_new(true).write(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        };
        // SAFETY: all pointers refer to live debugger-local data and handles outlive the write.
        let result = unsafe {
            write_dump(
                process,
                event.dwProcessId,
                HANDLE(file.as_raw_handle()),
                MiniDumpNormal,
                &raw const info,
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        if result.as_bool() {
            return Some(slot);
        }
        drop(file);
        let _ = fs::remove_file(path);
        break;
    }
    None
}
