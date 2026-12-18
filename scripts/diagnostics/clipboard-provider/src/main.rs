mod decode;
mod session;

use std::io::{self, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::ExitCode;
use std::ptr::null;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, thread};

use session::Session;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_TYPE_CHAR, FILE_TYPE_PIPE, GetFileType,
};
use windows_sys::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
use windows_sys::Win32::System::Console::*;
use windows_sys::Win32::System::Diagnostics::Etw::*;
use windows_sys::Win32::System::Threading::*;

const USAGE: &str =
    "Usage: clipboard-provider.exe --pid <open Snipping Tool PID> --seconds <1..30>";
const FAMILY: &str = "Microsoft.ScreenSketch_8wekyb3d8bbwe";
const LIMIT: usize = 128;
static CANCEL: AtomicBool = AtomicBool::new(false);
static FINISHED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn cancel(kind: u32) -> i32 {
    CANCEL.store(true, Ordering::Release);
    if !matches!(kind, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
        // Windows can terminate the console process as soon as a close handler returns.
        for _ in 0..90 {
            if FINISHED.load(Ordering::Acquire) {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
    1
}

fn check(stage: &str, code: u32) -> Result<(), String> {
    let hint = match code {
        ERROR_SUCCESS => return Ok(()),
        ERROR_ACCESS_DENIED => " (access denied, no permission changes attempted)",
        ERROR_ALREADY_EXISTS => " (session already exists, left untouched)",
        _ => "",
    };
    Err(format!("{stage} failed with Win32 error {code}{hint}"))
}

fn target(pid: u32) -> Result<OwnedHandle, String> {
    // SAFETY: query only package identity and process termination. Keep the handle
    // open through stop and drain so this PID cannot be recycled during the test.
    unsafe {
        let raw = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if raw.is_null() {
            return Err(format!("Cannot open PID {pid} (Win32 {})", GetLastError()));
        }
        let handle = OwnedHandle::from_raw_handle(raw);
        let mut name = [0u16; 128];
        let mut len = name.len() as u32;
        check(
            "GetPackageFamilyName",
            GetPackageFamilyName(raw, &mut len, name.as_mut_ptr()),
        )?;
        if !name
            .iter()
            .take(len as usize)
            .copied()
            .eq(FAMILY.encode_utf16().chain([0]))
        {
            return Err("Refusing PID outside Microsoft.ScreenSketch".into());
        }
        Ok(handle)
    }
}

struct Report {
    pid: u32,
    events: Vec<(i64, decode::Hit)>,
    unreadable: u32,
    overflow: bool,
}

unsafe extern "system" fn receive(record: *mut EVENT_RECORD) {
    // SAFETY: the worker holds the context alive until ProcessTrace returns.
    // No borrowed pointers survive the callback.
    let event = unsafe { &*record };
    let context = unsafe { &*event.UserContext.cast::<Mutex<Report>>() };
    let Ok(mut report) = context.lock() else {
        return;
    };
    if report.events.len() >= LIMIT {
        report.overflow = true;
        CANCEL.store(true, Ordering::Release);
        return;
    }
    match unsafe { decode::decode(event, report.pid) } {
        Ok(Some(hit)) => report.events.push((event.EventHeader.TimeStamp, hit)),
        Ok(None) => {}
        Err(()) => report.unreadable = report.unreadable.saturating_add(1),
    }
}

struct Consumer(PROCESSTRACE_HANDLE);
impl Drop for Consumer {
    fn drop(&mut self) {
        // SAFETY: the successful OpenTraceW handle is closed exactly once.
        unsafe {
            CloseTrace(self.0);
        }
    }
}

fn wait_for_copy(
    process: &OwnedHandle,
    seconds: u32,
    worker: &thread::JoinHandle<u32>,
) -> Result<&'static str, String> {
    let deadline = Instant::now() + Duration::from_secs(seconds.into());
    while Instant::now() < deadline {
        if CANCEL.load(Ordering::Acquire) {
            return Ok("cancelled or full");
        }
        if worker.is_finished() {
            return Err("ETW consumer ended early".into());
        }
        // SAFETY: process is an owned, synchronizable process handle.
        match unsafe { WaitForSingleObject(process.as_raw_handle(), 50) } {
            WAIT_TIMEOUT => {}
            WAIT_OBJECT_0 => return Ok("editor exited"),
            _ => return Err("Cannot wait on editor".into()),
        }
    }
    Ok("timeout")
}

fn run(pid: u32, seconds: u32) -> Result<(), String> {
    // No output path or file redirection. An in-memory parent may consume a pipe.
    if !matches!(
        unsafe { GetFileType(io::stdout().as_raw_handle()) },
        FILE_TYPE_CHAR | FILE_TYPE_PIPE
    ) {
        return Err("Use a console or an in-memory pipe".into());
    }
    let process = target(pid)?;
    if unsafe { SetConsoleCtrlHandler(Some(cancel), 1) } == 0 {
        return Err("Could not install cancellation handler".into());
    }
    let mut name: Vec<u16> = session::NAME.encode_utf16().chain([0]).collect();
    let mut session = Session::start(&name)?;
    let report = Arc::new(Mutex::new(Report {
        pid,
        events: Vec::with_capacity(LIMIT),
        unreadable: 0,
        overflow: false,
    }));
    let mut log = EVENT_TRACE_LOGFILEW {
        LoggerName: name.as_mut_ptr(),
        Context: Arc::as_ptr(&report).cast_mut().cast(),
        ..Default::default()
    };
    log.Anonymous1.ProcessTraceMode =
        PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
    log.Anonymous2.EventRecordCallback = Some(receive);
    // SAFETY: log has only a live logger name, callback and stable shared context.
    let handle = unsafe { OpenTraceW(&mut log) };
    if handle.Value == u64::MAX {
        return Err(format!("OpenTraceW failed with Win32 error {}", unsafe {
            GetLastError()
        }));
    }
    let consumer = Consumer(handle);
    let context = Arc::clone(&report);
    let worker = thread::Builder::new()
        .spawn(move || {
            // SAFETY: retain the callback context even if the controller unwinds.
            let _context = context;
            unsafe { ProcessTrace(&handle, 1, null(), null()) }
        })
        .map_err(|_| "Could not start ETW reader")?;
    let outcome = session.enable(pid).and_then(|()| {
        if CANCEL.load(Ordering::Acquire) || worker.is_finished()
            || unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } != WAIT_TIMEOUT
        {
            return Err("Capture cancelled before readiness".into());
        }
        // A stalled output pipe must never delay the controller's stop deadline.
        thread::Builder::new()
            .spawn(move || {
                let mut out = io::stdout().lock();
                let prompt = format!("READY pid={pid} for {seconds}s. Copy once in Snipping Tool, then paste.");
                if writeln!(out, "{prompt}").and_then(|()| out.flush()).is_err() {
                    CANCEL.store(true, Ordering::Release);
                }
            })
            .map_err(|_| "Could not signal readiness")?;
        wait_for_copy(&process, seconds, &worker)
    });

    // STOP flushes the last partial buffer and lets ProcessTrace drain. On stop failure
    // close the reader to unblock it, and retry owned-session cleanup before returning.
    let stopped = session.stop();
    drop(session);
    if stopped.is_err() {
        drop(consumer);
    }
    let result = worker.join();
    FINISHED.store(true, Ordering::Release);
    let (lost, buffers) = stopped?;
    let status = result.map_err(|_| "ETW reader failed")?;
    let why = outcome?;
    check("ProcessTrace", status)?;
    let report = report.lock().map_err(|_| "ETW reader failed")?;
    for (filetime, hit) in &report.events {
        // Milliseconds since Unix epoch (UTC), retaining the actual ETW event time.
        let ms = filetime / 10_000 - 11_644_473_600_000;
        println!("utc_ms={ms} pid={pid} {hit}");
    }
    println!(
        "STOPPED ({why}) accepted={} unreadable={} lost_events={lost} lost_buffers={buffers} full={}",
        report.events.len(),
        report.unreadable,
        report.overflow
    );
    Ok(())
}

fn parse(args: &[String]) -> Option<(u32, u32)> {
    let [flag, pid, duration, seconds] = args else {
        return None;
    };
    let pid = pid.parse().ok()?;
    let seconds = seconds.parse().ok()?;
    (flag == "--pid" && duration == "--seconds" && pid != 0 && (1..=30).contains(&seconds))
        .then_some((pid, seconds))
}

fn main() -> ExitCode {
    let Some((pid, seconds)) = parse(&env::args().skip(1).collect::<Vec<_>>()) else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    let result = run(pid, seconds);
    FINISHED.store(true, Ordering::Release);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
